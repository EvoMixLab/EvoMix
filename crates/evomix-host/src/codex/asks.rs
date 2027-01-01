//! What Codex asks a person, from its request to the line with the answer.

mod approval;
mod edits;
mod fields;
mod names;
mod rights;

use std::collections::{HashMap, HashSet};

use evomix_protocol::{About, Answer, Refusals, Request, Why};
use serde_json::{Value, json};

use self::fields::{Fields, Unclear};
use self::names::Names;
use super::calls::Calls;
use super::message::{self, Message};
use crate::{Event, Step};

const COMMAND: &str = "item/commandExecution/requestApproval";
const FILES: &str = "item/fileChange/requestApproval";

/// How EvoMix calls its own request to end a turn. The identifier of the turn follows.
pub const INTERRUPT: &str = "interrupt:";

/// Whether EvoMix asks a person. It cannot do so yet for an input or a connection, which Codex
/// requests like a command.
pub fn can_be_shown(method: &str, params: &Value) -> bool {
    let is_other = params["kind"] == "writeStdin" || !params["networkApprovalContext"].is_null();
    method == FILES || method == COMMAND && !is_other
}

/// The most bytes that a request can have in its stored form.
const LARGEST: usize = 32 << 20;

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
    thread: String,
    turn: String,
    name: Option<Name>,
    /// Until somebody hears of it, which takes the name of the one that asks.
    untold: Option<Request>,
}

/// The thread and the identifier by which Codex finds the request when the answer comes. Of two with the
/// same name it only knows the last one, and that one need not arrive last.
type Name = (String, String);

impl Asks {
    /// Codex wants something that a person has to allow. `own` is the thread of the session, and all
    /// others belong to subagents. What the person could not see in full is refused.
    pub fn asked(&mut self, method: &str, message: Message, own: Option<&str>) -> Step {
        let id = message.id.unwrap_or_default();
        let name = name(&message.params);
        let is_same = |open: &Open| open.name == name;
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
                    thread,
                    turn,
                    name,
                    untold: Some(request),
                });
                self.tell(own)
            }
            Err(unclear) => {
                events.push(Event::Failed(unclear.explain()));
                Step {
                    lines: vec![decision(&id, "decline")],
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
        let item: String = fields.need("itemId")?;
        let reason: Option<String> = fields.take("reason")?;
        let is_own = own == Some(thread.as_str());
        let mut approval = if method == COMMAND {
            approval::command(method, fields)?
        } else {
            let call = self.calls.item(&thread, &item);
            approval::files(fields, call, reason.is_some())?
        };
        approval.only_subagent = !is_own;
        let request = Request {
            subagent: None,
            call: (is_own && self.shown.contains(&item)).then_some(item),
            reason,
            // A reason goes to Codex as a message, and a subagent would not get it.
            refusals: Refusals {
                ends_turn: is_own,
                goes_on: true,
                with_reason: is_own,
            },
            about: About::Approval(approval),
        };
        let form = serde_json::to_string(&request).unwrap_or_default();
        if form.len() > LARGEST {
            return Err(Unclear::TooBig);
        }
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
        let (word, ends_turn) = match answer {
            Answer::Allow { grants } if grants.is_empty() => ("accept", false),
            Answer::Allow { .. } => ("acceptForSession", false),
            Answer::Refuse { goes_on: false, .. } => ("cancel", true),
            Answer::Refuse { .. } | Answer::Reply(_) => ("decline", false),
        };
        // A script can go on in a later turn, and `cancel` would only end its own one.
        let running = self.turns.get(&open.thread);
        let line = match running.filter(|running| ends_turn && **running != open.turn) {
            Some(running) => interrupt(&open.thread, running),
            None => decision(&open.id, word),
        };
        let others = |other: &Open| ends_turn && other.thread == open.thread;
        Step {
            lines: vec![line],
            // Codex forgets them, and says so only when the turn has ended.
            events: self.withdraw(others),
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
                return self.withdraw(|open| open.thread == thread);
            }
            // It can begin a turn while it still finishes the one before.
            "turn/completed" if self.turns.get(thread).is_none_or(|last| last == turn) => {
                self.turns.remove(thread);
                if params["turn"]["status"] == "interrupted" {
                    self.calls.forget(thread);
                }
                return self.withdraw(|open| open.thread == thread);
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

fn name(params: &Value) -> Option<Name> {
    let id = params["approvalId"]
        .as_str()
        .or(params["itemId"].as_str())?;
    Some((params["threadId"].as_str()?.to_owned(), id.to_owned()))
}

fn decision(id: &Value, word: &str) -> String {
    json!({ "id": id, "result": { "decision": word } }).to_string()
}

fn interrupt(thread: &str, turn: &str) -> String {
    let params = json!({ "threadId": thread, "turnId": turn });
    message::request(format!("{INTERRUPT}{turn}"), "turn/interrupt", &params)
}
