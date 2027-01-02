//! What Claude Code asks a person, from its request to the line with the answer.

mod action;
mod change;
mod grant;

use agent_client_protocol::v1::schema::{
    Meta, PermissionOption, PermissionOptionId, PermissionOptionKind, RequestPermissionOutcome,
    RequestPermissionRequest, RequestPermissionResponse, SelectedPermissionOutcome,
};
use evomix_protocol::{About, Answer, Approval, Grant, Refusals, Request, Why};
use serde::Deserialize;
use serde_json::{Value, json};

use self::grant::Offer;
use super::{ClaudeCode, failures, message};
use crate::acp::permissions::{
    ALLOW_ONCE, ALSO_ALLOW_META_KEY, REASON_META_KEY, REJECT_AND_STOP, REJECT_ONCE,
    REJECT_WITH_REASON,
};
use crate::agent::NOT_SHOWN;
use crate::fields::{Fields, Unclear};
use crate::{AgentKind, Event, Step};

const NOT_YET: &str = "EvoMix cannot ask the person yet, so it declined this.";

#[derive(Default)]
pub struct Requests {
    /// What Claude Code waits for, in the order in which it has asked.
    open: Vec<Open>,
    /// What people have added to the folder of the session since Claude Code has started.
    folders: Vec<String>,
}

struct Open {
    /// What the server calls the request.
    id: Value,
    /// What the host calls it.
    name: String,
    /// A subagent goes on after the end of a turn.
    is_subagent: bool,
    /// What the person can allow for the session.
    offers: Vec<Offer>,
}

/// What the server says about a request besides ACP.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Marks {
    #[serde(rename = "evomix/tool")]
    tool: Option<String>,
    #[serde(rename = "evomix/cwd")]
    folder: Option<String>,
    #[serde(rename = "evomix/workFolder")]
    work_folder: Option<String>,
    #[serde(rename = "evomix/reads")]
    reads: Option<String>,
    #[serde(rename = "evomix/mcpServer")]
    server: Option<Fields>,
    #[serde(rename = "evomix/subagent")]
    subagent: Option<Subagent>,
    #[serde(rename = "evomix/terminalQuestion")]
    is_in_terminal: bool,
}

#[derive(Deserialize)]
struct Subagent {
    #[serde(rename = "type")]
    name: String,
}

impl ClaudeCode {
    /// Claude Code asks for something. What nobody can be asked is declined at once, so that nothing
    /// waits for ever.
    pub(super) fn asked(&mut self, id: Value, method: &str, params: Value) -> Step {
        if method != "session/request_permission" {
            let line = message::refusal(&id, -32601, "EvoMix cannot answer this yet");
            let reason = format!("Claude Code asked for {method}, which EvoMix cannot answer yet.");
            return refused(line, reason);
        }
        let asked: RequestPermissionRequest = match serde_json::from_value(params) {
            Ok(asked) => asked,
            Err(error) => {
                let reason = failures::unreadable_request(&error.to_string());
                return refused(
                    respond(&id, RequestPermissionOutcome::Cancelled, None),
                    reason,
                );
            }
        };
        if is_question(&asked) {
            return refused(decline(&id, &asked.options, NOT_YET), question(&asked));
        }
        match self.request_of(&asked) {
            Ok((request, offers)) => {
                let name = id.to_string();
                self.requests.open.push(Open {
                    id,
                    name: name.clone(),
                    is_subagent: request.subagent.is_some(),
                    offers,
                });
                let event = Event::Asked {
                    id: name,
                    request: Box::new(request),
                };
                Step {
                    events: vec![event],
                    ..Step::default()
                }
            }
            Err(unclear) => {
                let line = decline(&id, &asked.options, NOT_SHOWN);
                refused(line, unclear.explain(AgentKind::ClaudeCode))
            }
        }
    }

    /// What the person sees, and the options behind what they can allow for the session.
    fn request_of(
        &self,
        asked: &RequestPermissionRequest,
    ) -> Result<(Request, Vec<Offer>), Unclear> {
        let marks = Value::Object(asked.meta.clone().unwrap_or_default());
        let marks: Marks = serde_json::from_value(marks).map_err(|error| {
            Unclear::Incomplete(format!("EvoMix cannot read its `_meta`: {error}"))
        })?;
        if marks.is_in_terminal {
            let request = Request {
                subagent: None,
                call: None,
                reason: None,
                refusals: Refusals::default(),
                about: About::Terminal,
            };
            return Ok((request, Vec::new()));
        }
        let tool = marks.tool.ok_or_else(|| Unclear::missing("evomix/tool"))?;
        let call = &asked.tool_call;
        let input = call.fields.raw_input.clone().unwrap_or_default();
        let input = serde_json::from_value(input).map_err(|_| Unclear::unreadable("rawInput"))?;
        let place = action::Place {
            folder: marks.folder.as_deref(),
            reads: marks.reads,
        };
        let (action, details) = action::read(&tool, input, place, marks.server)?;
        let mut folders = vec![self.folder.display().to_string()];
        folders.extend_from_slice(&self.requests.folders);
        // All that Claude Code may do also counts where it works, which can be a worktree.
        for place in [marks.work_folder, marks.folder].into_iter().flatten() {
            if !folders.iter().any(|folder| grant::covers(folder, &place)) {
                folders.push(place);
            }
        }
        let offers = grant::read(&asked.options, &tool, &action, &folders);
        let has = |id: &str| asked.options.iter().any(|option| is(option, id));
        let call = call.tool_call_id.0.to_string();
        let request = Request {
            subagent: marks.subagent.map(|subagent| subagent.name),
            call: self.calls.contains_key(&call).then_some(call),
            reason: None,
            refusals: Refusals {
                ends_turn: has(REJECT_AND_STOP),
                goes_on: has(REJECT_ONCE),
                with_reason: has(REJECT_WITH_REASON),
            },
            about: About::Approval(Approval {
                action,
                details,
                grants: offers.iter().map(|offer| offer.grant.clone()).collect(),
                only_subagent: false,
            }),
        };
        Unclear::check_size(&request)?;
        Ok((request, offers))
    }

    /// The person has answered. The host only passes on what fits the request.
    pub(super) fn decide(&mut self, request: &str, answer: &Answer) -> Step {
        let open = &mut self.requests.open;
        let Some(place) = open.iter().position(|open| open.name == request) else {
            return Step::default();
        };
        let open = open.remove(place);
        let (option, more) = match answer {
            Answer::Allow { grants } => self.requests.allow(&open, grants),
            Answer::Refuse { reason, goes_on } => {
                let option = match (reason, goes_on) {
                    (_, false) => REJECT_AND_STOP,
                    (Some(_), true) => REJECT_WITH_REASON,
                    (None, true) => REJECT_ONCE,
                };
                let reason = reason.as_ref();
                (
                    option,
                    reason.map(|reason| (REASON_META_KEY, json!(reason))),
                )
            }
            Answer::Reply(_) => (REJECT_ONCE, None),
        };
        let step = Step {
            lines: vec![respond(
                &open.id,
                selected(PermissionOptionId::new(option)),
                more,
            )],
            ..Step::default()
        };
        if option == REJECT_AND_STOP {
            // If nothing runs, nobody else says that Claude Code waits.
            return self.close(step);
        }
        step
    }

    /// `$/cancel_request`: the server does not wait for the answer any more.
    pub(super) fn cancelled(&mut self, params: &Value) -> Step {
        self.requests.end(|open| open.id == params["requestId"])
    }
}

/// A key in the `_meta` of an answer, and its value.
type More = (&'static str, Value);

impl Requests {
    /// The option that the person has chosen, and the others that count too.
    fn allow<'open>(&mut self, open: &'open Open, places: &[usize]) -> (&'open str, Option<More>) {
        let offers = places.iter().filter_map(|place| open.offers.get(*place));
        let mut options = Vec::new();
        for offer in offers {
            if let Grant::MoreFolders(folders) = &offer.grant {
                for folder in folders {
                    if !self.folders.contains(folder) {
                        self.folders.push(folder.clone());
                    }
                }
            }
            options.push(offer.option.as_str());
        }
        match options.as_slice() {
            [] => (ALLOW_ONCE, None),
            [option] => (*option, None),
            [option, others @ ..] => (*option, Some((ALSO_ALLOW_META_KEY, json!(others)))),
        }
    }

    /// Withdraws what Claude Code itself has asked in a turn that is over.
    pub fn end_turn(&mut self) -> Step {
        self.end(|open| !open.is_subagent)
    }

    /// The server still gets an answer to each request, as the protocol wants it.
    fn end(&mut self, is_over: impl Fn(&Open) -> bool) -> Step {
        let mut step = Step::default();
        for open in self.open.extract_if(.., |open| is_over(open)) {
            let cancelled = RequestPermissionOutcome::Cancelled;
            step.lines.push(respond(&open.id, cancelled, None));
            step.events.push(Event::Withdrawn {
                id: open.name,
                why: Why::Over,
            });
        }
        step
    }
}

/// Claude Code wants to know something. Everything that can be allowed can also be allowed once.
fn is_question(asked: &RequestPermissionRequest) -> bool {
    let is_choice = |option: &PermissionOption| {
        option.kind == PermissionOptionKind::AllowOnce && !is(option, ALLOW_ONCE)
    };
    asked.options.iter().any(is_choice)
}

fn is(option: &PermissionOption, id: &str) -> bool {
    option.option_id.0.as_ref() == id
}

fn question(asked: &RequestPermissionRequest) -> String {
    let title = asked.tool_call.fields.title.as_deref();
    format!(
        "Claude Code asked to use {}, which needs your approval. \
         EvoMix cannot ask you yet, so it declined.",
        title.unwrap_or("a tool")
    )
}

fn refused(line: String, reason: String) -> Step {
    Step {
        lines: vec![line],
        events: vec![Event::Failed(reason)],
        ..Step::default()
    }
}

/// The reason option, else the first option that rejects, else nothing: the question is cancelled.
fn decline(id: &Value, options: &[PermissionOption], reason: &str) -> String {
    if options.iter().any(|option| is(option, REJECT_WITH_REASON)) {
        let reason = (REASON_META_KEY, json!(reason));
        return respond(id, selected(REJECT_WITH_REASON.into()), Some(reason));
    }
    let reject = options
        .iter()
        .find(|option| option.kind == PermissionOptionKind::RejectOnce);
    let outcome = reject.map_or(RequestPermissionOutcome::Cancelled, |option| {
        selected(option.option_id.clone())
    });
    respond(id, outcome, None)
}

fn selected(option: PermissionOptionId) -> RequestPermissionOutcome {
    RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(option))
}

fn respond(id: &Value, outcome: RequestPermissionOutcome, more: Option<More>) -> String {
    let meta = more.map(|(key, value)| Meta::from_iter([(key.to_owned(), value)]));
    let response = RequestPermissionResponse::new(outcome).meta(meta);
    match message::encode(&response) {
        Ok(result) => message::answer(id, &result),
        Err(reason) => message::refusal(id, -32603, &reason),
    }
}
