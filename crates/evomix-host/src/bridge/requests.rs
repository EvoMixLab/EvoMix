//! What Claude Code asks a person, from its request to the line with the answer.

mod action;
mod change;
mod grant;

use std::time::Duration;

use agent_client_protocol::v1::schema::{
    Meta, PermissionOption, PermissionOptionId, PermissionOptionKind, RequestPermissionOutcome,
    RequestPermissionRequest, RequestPermissionResponse, SelectedPermissionOutcome,
};
use evomix_protocol::{About, Answer, Approval, Refusals, Request, Why};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::Instant;

use super::{ClaudeCode, failures, message};
use crate::acp::permissions::{
    ALLOW_ONCE, ALLOW_SESSION, REASON_META_KEY, REJECT_AND_STOP, REJECT_ONCE, REJECT_WITH_REASON,
};
use crate::acp::settings::DEFAULT_APPROVAL_EXPIRY_SECS;
use crate::agent::NOT_SHOWN;
use crate::fields::{Fields, Unclear};
use crate::{AgentKind, Event, Step};

const NOT_YET: &str = "EvoMix cannot ask the person yet, so it declined this.";

/// When the server cancels a request after this time, its limit has passed. It counts a little longer
/// than the bridge, which reads the request later.
const LIMIT: Duration = Duration::from_secs(DEFAULT_APPROVAL_EXPIRY_SECS - 30);

/// What Claude Code waits for, in the order in which it has asked.
#[derive(Default)]
pub struct Requests(Vec<Open>);

struct Open {
    /// What the server calls the request.
    id: Value,
    /// What the host calls it.
    name: String,
    /// A subagent goes on after the end of a turn.
    is_subagent: bool,
    /// When the limit of the server has passed, if it has one for this request.
    expires: Option<Instant>,
}

/// What the server says about a request besides ACP.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Marks {
    #[serde(rename = "evomix/tool")]
    tool: Option<String>,
    #[serde(rename = "evomix/cwd")]
    folder: Option<String>,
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
            Ok(request) => {
                let name = id.to_string();
                self.requests.0.push(Open {
                    id,
                    name: name.clone(),
                    is_subagent: request.subagent.is_some(),
                    expires: (request.about != About::Terminal).then(|| Instant::now() + LIMIT),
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

    /// What the person sees.
    fn request_of(&self, asked: &RequestPermissionRequest) -> Result<Request, Unclear> {
        let marks = Value::Object(asked.meta.clone().unwrap_or_default());
        let marks: Marks = serde_json::from_value(marks).map_err(|error| {
            Unclear::Incomplete(format!("EvoMix cannot read its `_meta`: {error}"))
        })?;
        if marks.is_in_terminal {
            return Ok(Request {
                subagent: None,
                call: None,
                reason: None,
                refusals: Refusals::default(),
                about: About::Terminal,
            });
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
        let session = asked
            .options
            .iter()
            .find(|option| is(option, ALLOW_SESSION));
        let grants = session.and_then(|option| grant::read(option, &tool, &action));
        let offers = |id: &str| asked.options.iter().any(|option| is(option, id));
        let call = call.tool_call_id.0.to_string();
        let request = Request {
            subagent: marks.subagent.map(|subagent| subagent.name),
            call: self.calls.contains_key(&call).then_some(call),
            reason: None,
            refusals: Refusals {
                ends_turn: offers(REJECT_AND_STOP),
                goes_on: offers(REJECT_ONCE),
                with_reason: offers(REJECT_WITH_REASON),
            },
            about: About::Approval(Approval {
                action,
                details,
                grants: grants.into_iter().collect(),
                only_subagent: false,
            }),
        };
        Unclear::check_size(&request)?;
        Ok(request)
    }

    /// The person has answered. The host only passes on what fits the request.
    pub(super) fn decide(&mut self, request: &str, answer: &Answer) -> Step {
        let open = &mut self.requests.0;
        let Some(place) = open.iter().position(|open| open.name == request) else {
            return Step::default();
        };
        let open = open.remove(place);
        let (option, reason) = match answer {
            Answer::Allow { grants } if grants.is_empty() => (ALLOW_ONCE, None),
            Answer::Allow { .. } => (ALLOW_SESSION, None),
            Answer::Refuse {
                reason,
                goes_on: false,
            } => (REJECT_AND_STOP, reason.as_deref()),
            Answer::Refuse {
                reason: Some(reason),
                ..
            } => (REJECT_WITH_REASON, Some(reason.as_str())),
            Answer::Refuse { .. } | Answer::Reply(_) => (REJECT_ONCE, None),
        };
        let step = Step {
            lines: vec![respond(&open.id, selected(option.into()), reason)],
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

impl Requests {
    /// Withdraws what Claude Code itself has asked in a turn that is over.
    pub fn end_turn(&mut self) -> Step {
        self.end(|open| !open.is_subagent)
    }

    /// The server still gets an answer to each request, as the protocol wants it.
    fn end(&mut self, is_over: impl Fn(&Open) -> bool) -> Step {
        let mut step = Step::default();
        for open in self.0.extract_if(.., |open| is_over(open)) {
            let cancelled = RequestPermissionOutcome::Cancelled;
            step.lines.push(respond(&open.id, cancelled, None));
            let has_expired = open.expires.is_some_and(|end| Instant::now() >= end);
            step.events.push(Event::Withdrawn {
                id: open.name,
                why: if has_expired { Why::Expired } else { Why::Over },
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

fn respond(id: &Value, outcome: RequestPermissionOutcome, reason: Option<&str>) -> String {
    let meta = reason.map(|text| Meta::from_iter([(REASON_META_KEY.to_owned(), json!(text))]));
    let response = RequestPermissionResponse::new(outcome).meta(meta);
    match message::encode(&response) {
        Ok(result) => message::answer(id, &result),
        Err(reason) => message::refusal(id, -32603, &reason),
    }
}
