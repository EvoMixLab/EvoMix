//! What Codex asks a person, from its request to the line with the answer.

mod approval;
mod fields;
mod names;
mod rights;

use std::collections::HashSet;

use evomix_protocol::{About, Answer, Refusals, Request, Why};
use serde_json::{Value, json};

use self::fields::{Fields, Unclear};
use self::names::Names;
use super::changes::Changes;
use super::message::Message;
use crate::{Event, Step};

const COMMAND: &str = "item/commandExecution/requestApproval";
const FILES: &str = "item/fileChange/requestApproval";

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
    /// The tool calls that the conversation shows.
    calls: HashSet<String>,
    changes: Changes,
    names: Names,
}

struct Open {
    /// What Codex calls the request.
    id: Value,
    thread: String,
    turn: String,
    /// Until somebody hears of it, which takes the name of the one that asks.
    untold: Option<Request>,
}

impl Asks {
    /// Codex wants something that a person has to allow. `own` is the thread of the session, and all
    /// others belong to subagents. What the person could not see in full is refused.
    pub fn asked(&mut self, method: &str, message: Message, own: Option<&str>) -> Step {
        let id = message.id.unwrap_or_default();
        match self.read(method, id.clone(), message.params, own) {
            Ok(open) => {
                self.open.push(open);
                self.tell(own)
            }
            Err(unclear) => Step {
                lines: vec![decision(&id, "decline")],
                events: vec![Event::Failed(unclear.explain())],
                ..Step::default()
            },
        }
    }

    fn read(
        &self,
        method: &str,
        id: Value,
        params: Value,
        own: Option<&str>,
    ) -> Result<Open, Unclear> {
        let mut fields: Fields = serde_json::from_value(params).unwrap_or_default();
        let thread: String = fields.need("threadId")?;
        let turn: String = fields.need("turnId")?;
        let item: String = fields.need("itemId")?;
        let reason: Option<String> = fields.take("reason")?;
        let is_own = own == Some(thread.as_str());
        let mut approval = if method == COMMAND {
            approval::command(method, fields)?
        } else {
            let files = self.changes.of(&thread, &item);
            approval::files(fields, files, reason.is_some())?
        };
        approval.only_subagent = !is_own;
        let request = Request {
            subagent: None,
            call: (is_own && self.calls.contains(&item)).then_some(item),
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
        Ok(Open {
            id,
            thread,
            turn,
            untold: Some(request),
        })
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

    /// Codex says who a subagent is. `None` if this is no answer to what was asked.
    pub fn named(&mut self, answer: &Message, own: Option<&str>) -> Option<Step> {
        let thread = answer.id.as_ref()?.as_str()?;
        let is_wanted = self.names.answered(thread, &answer.result);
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
        let others = |other: &Open| ends_turn && other.turn == open.turn;
        Step {
            lines: vec![decision(&open.id, word)],
            // Codex forgets them, and says so only when the turn has ended.
            events: self.withdraw(others),
            ..Step::default()
        }
    }

    /// What a notification says about the open requests. It can come from any thread.
    pub fn notice(&mut self, method: &str, params: &Value) -> Vec<Event> {
        match method {
            "item/started" if params["item"]["type"] == "fileChange" => {
                self.changes.begin(params);
                Vec::new()
            }
            "item/completed" => {
                self.changes.end(params);
                Vec::new()
            }
            "serverRequest/resolved" => self.withdraw(|open| open.id == params["requestId"]),
            "turn/completed" => {
                let turn = params["turn"]["id"].as_str().unwrap_or_default();
                self.changes.end_turn(turn);
                self.withdraw(|open| open.turn == turn)
            }
            _ => Vec::new(),
        }
    }

    /// Remembers the tool calls that a request can belong to.
    pub fn told(&mut self, step: &Step) {
        for event in &step.events {
            if let Event::ToolStarted { id, .. } = event {
                self.calls.insert(id.clone());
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

fn decision(id: &Value, word: &str) -> String {
    json!({ "id": id, "result": { "decision": word } }).to_string()
}
