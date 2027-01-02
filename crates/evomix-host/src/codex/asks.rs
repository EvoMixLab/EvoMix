//! What Codex asks a person, from its request to the line with the answer.

mod approval;
mod edits;
mod form;
mod names;
mod rights;
mod tool;

use std::collections::{HashMap, HashSet};

use evomix_protocol::{About, Answer, Approval, Refusals, Request, Why};
use serde_json::{Value, json};

pub use self::form::Form;
use self::form::Name;
use self::names::Names;
use super::calls::Calls;
use super::message::{self, Message};
use crate::fields::{Fields, Unclear};
use crate::{AgentKind, Event, Step};

/// How EvoMix calls its own request to end a turn. The identifier of the turn follows.
pub const INTERRUPT: &str = "interrupt:";

#[derive(Default)]
pub struct Asks {
    /// What Codex waits for, in the order in which it has asked.
    open: Vec<Open>,
    /// The turn of each thread that has begun last, as long as it runs.
    turns: HashMap<String, String>,
    /// The tool calls that the conversation shows.
    shown: HashSet<String>,
    calls: Calls,
    names: Names,
}

struct Open {
    /// What Codex calls the request.
    id: Value,
    form: Form,
    thread: String,
    turn: String,
    name: Option<Name>,
    /// Until somebody hears of it, which takes the name of the one that asks.
    untold: Option<Request>,
}

impl Open {
    fn is_tool_of(&self, thread: &str) -> bool {
        matches!(self.form, Form::Tool) && self.thread == thread
    }

    fn refusal(&self) -> String {
        result(&self.id, &self.form.refusal())
    }
}

impl Asks {
    /// Codex wants something that a person has to allow. `own` is the thread of the session, and all
    /// others belong to subagents. What the person could not see in full is refused.
    pub fn asked(&mut self, method: &str, form: Form, message: Message, own: Option<&str>) -> Step {
        let id = message.id.unwrap_or_default();
        let thread = message.params["threadId"].as_str().unwrap_or_default();
        let thread = thread.to_owned();
        let name = form.name(&message.params);
        if method == form::COMMAND {
            self.calls.ask(&message.params);
        }
        let is_same = |open: &Open| name.is_some() && open.name == name;
        let is_double = self.open.iter().any(is_same);
        let mut events = self.withdraw(is_same);
        let wanted = if is_double {
            Err(Unclear::Double)
        } else {
            self.read(method, message.params, own)
        };
        match wanted {
            Ok((thread, turn, request)) => {
                self.open.push(Open {
                    id,
                    form,
                    thread,
                    turn,
                    name,
                    untold: Some(request),
                });
                self.tell(own)
            }
            Err(unclear) => {
                if let Some((thread, request)) = &name {
                    self.calls.refuse(thread, request);
                }
                // Codex does not say which of its tools an open request is about, so all of them go.
                let is_double = matches!((&unclear, &form), (Unclear::Double, Form::Tool));
                let is_tool = |open: &Open| is_double && open.is_tool_of(&thread);
                let others = self.open.iter().filter(|open| is_tool(open));
                let mut lines: Vec<_> = others.map(Open::refusal).collect();
                lines.push(result(&id, &form.refusal()));
                events.extend(self.withdraw(is_tool));
                events.push(Event::Failed(unclear.explain(AgentKind::Codex)));
                Step {
                    lines,
                    events,
                    ..Step::default()
                }
            }
        }
    }

    /// The thread, the turn and the request.
    fn read(
        &self,
        method: &str,
        params: Value,
        own: Option<&str>,
    ) -> Result<(String, String, Request), Unclear> {
        let mut fields: Fields = serde_json::from_value(params).unwrap_or_default();
        let thread: String = fields.need("threadId")?;
        let turn: String = fields.need("turnId")?;
        let is_own = own == Some(thread.as_str());
        let wanted = approval::read(method, fields, &thread, &self.calls)?;
        let is_shown = |item: &String| is_own && self.shown.contains(item);
        let request = Request {
            subagent: None,
            call: wanted.item.filter(is_shown),
            reason: wanted.reason,
            // A reason goes to Codex as a message, and a subagent would not get it.
            refusals: Refusals {
                ends_turn: is_own,
                goes_on: true,
                with_reason: is_own,
            },
            about: About::Approval(Approval {
                only_subagent: !is_own,
                ..wanted.approval
            }),
        };
        Unclear::check_size(&request)?;
        Ok((thread, turn, request))
    }

    /// Reports the requests that nobody has heard of yet, if it is known who asks.
    fn tell(&mut self, own: Option<&str>) -> Step {
        let mut step = Step::default();
        for open in &mut self.open {
            let Some(mut request) = open.untold.take() else {
                continue;
            };
            if own != Some(open.thread.as_str()) {
                let Some(name) = self.names.of(&open.thread) else {
                    step.lines.extend(self.names.ask(&open.thread));
                    open.untold = Some(request);
                    continue;
                };
                request.subagent = Some(name.to_owned());
            }
            step.events.push(Event::Asked {
                id: open.id.to_string(),
                request: Box::new(request),
            });
        }
        step
    }

    /// Codex says who a subagent is. `None` if nobody has asked for this thread.
    pub fn named(&mut self, thread: &str, answer: &Value, own: Option<&str>) -> Option<Step> {
        let is_wanted = self.names.answered(thread, answer);
        is_wanted.then(|| self.tell(own))
    }

    /// The person has answered. The host only passes on what fits the request.
    pub fn answer(&mut self, request: &str, answer: &Answer) -> Step {
        let id: Value = serde_json::from_str(request).unwrap_or_default();
        let Some(place) = self.open.iter().position(|open| open.id == id) else {
            return Step::default();
        };
        let open = self.open.remove(place);
        let ends_turn = matches!(answer, Answer::Refuse { goes_on: false, .. });
        // `cancel` ends the turn of its request, but a script can go on in a later one. And for rights and
        // tools Codex has no such answer.
        let cancels =
            |running: &String| matches!(open.form, Form::Decision) && *running == open.turn;
        let line = match self.turns.get(&open.thread) {
            Some(running) if ends_turn && !cancels(running) => interrupt(&open.thread, running),
            // In Codex 0.160.0, `cancel` ends whatever runs when it arrives.
            None if ends_turn => result(&open.id, &open.form.refusal()),
            _ => result(&open.id, &open.form.result(answer)),
        };
        if let (Answer::Refuse { .. }, Some((thread, request))) = (answer, &open.name) {
            self.calls.refuse(thread, request);
        }
        // Codex forgets the others too, and says so only when the turn has ended.
        let events = ends_turn.then(|| self.forget(&open.thread));
        Step {
            lines: vec![line],
            events: events.unwrap_or_default(),
            ..Step::default()
        }
    }

    /// What a notification says about the open requests. It can come from any thread.
    pub fn notice(&mut self, method: &str, params: &Value) -> Vec<Event> {
        let thread = params["threadId"].as_str().unwrap_or_default();
        let turn = params["turn"]["id"].as_str().unwrap_or_default();
        match method {
            "item/started" => self.calls.begin(params),
            "item/completed" => self.calls.end(params),
            "serverRequest/resolved" => {
                return self.withdraw(|open| open.id == params["requestId"]);
            }
            // Codex drops all requests of a thread then, whatever turn they name.
            "turn/started" => {
                self.turns.insert(thread.to_owned(), turn.to_owned());
                return self.forget(thread);
            }
            // It can begin a turn while it still finishes the one before.
            "turn/completed" if self.turns.get(thread).is_none_or(|last| last == turn) => {
                self.turns.remove(thread);
                let was_interrupted = params["turn"]["status"] == "interrupted";
                self.calls.end_turn(thread, was_interrupted);
                return self.forget(thread);
            }
            _ => {}
        }
        Vec::new()
    }

    /// Remembers the tool calls that a request can belong to.
    pub fn told(&mut self, step: &Step) {
        for event in &step.events {
            if let Event::ToolStarted { id, .. } = event {
                self.shown.insert(id.clone());
            }
        }
    }

    /// Codex has dropped all requests of this thread, so what they wanted never begins.
    fn forget(&mut self, thread: &str) -> Vec<Event> {
        let open = self.open.iter().filter(|open| open.thread == thread);
        for (thread, request) in open.filter_map(|open| open.name.as_ref()) {
            self.calls.refuse(thread, request);
        }
        self.withdraw(|open| open.thread == thread)
    }

    fn withdraw(&mut self, is_over: impl Fn(&Open) -> bool) -> Vec<Event> {
        let over = self.open.extract_if(.., |open| is_over(open));
        let told = over.filter(|open| open.untold.is_none());
        told.map(|open| Event::Withdrawn {
            id: open.id.to_string(),
            why: Why::Over,
        })
        .collect()
    }
}

fn result(id: &Value, result: &Value) -> String {
    json!({ "id": id, "result": result }).to_string()
}

fn interrupt(thread: &str, turn: &str) -> String {
    let params = json!({ "threadId": thread, "turnId": turn });
    message::request(format!("{INTERRUPT}{turn}"), "turn/interrupt", &params)
}
