//! What Codex tells about its turns.

use std::ops::RangeInclusive;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::given::Given;
use super::hook::HookParams;
use super::items::Item;
use super::message::{failed, reported};
use crate::answer::Answer;
use crate::{Event, Step};

const NOT_TAKEN: &str = "Codex did not take the message.\nSend the message again.";

/// What is known about the turns of this run.
#[derive(Default)]
pub struct Turns {
    /// The turn that started last.
    turn: Option<String>,
    /// Codex can begin a turn while it still finishes the one before.
    running: Vec<Running>,
    given: Given,
    pub answer: Answer,
    /// The tokens of the thread that were already reported, or that older turns used.
    counted: Option<Tokens>,
}

struct Running {
    turn: String,
    /// Its error, which Codex tells again when the turn ends.
    reported: Option<String>,
}

#[derive(Deserialize, Clone, Copy, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Tokens {
    input_tokens: u64,
    output_tokens: u64,
}

#[derive(Deserialize)]
struct TurnParams {
    turn: Turn,
}

#[derive(Deserialize)]
struct Turn {
    id: String,
    status: Option<String>,
    error: Option<TurnError>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TurnError {
    message: String,
    additional_details: Option<String>,
    #[serde(default)]
    codex_error_info: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ErrorParams {
    turn_id: String,
    error: TurnError,
    will_retry: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItemParams {
    turn_id: String,
    item: Item,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeltaParams {
    item_id: String,
    delta: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UsageParams {
    turn_id: String,
    token_usage: TokenUsage,
}

#[derive(Deserialize)]
struct TokenUsage {
    total: Tokens,
    last: Tokens,
}

impl Turns {
    /// Reads a notification. Those of other threads belong to sub-agents and are left out.
    pub fn notice(&mut self, method: &str, params: Value, thread: Option<&str>) -> Step {
        if is_about_another(thread, &params) {
            return Step::default();
        }
        let step = match method {
            "turn/started" => read(method, params).map(|params| self.started(params)),
            "turn/completed" => read(method, params).map(|params| self.completed(params)),
            "error" => read(method, params).map(|params| self.error(params)),
            "item/started" => read(method, params).map(|params| self.item_started(params)),
            "item/completed" => read(method, params).map(|params| self.item_completed(params)),
            "item/agentMessage/delta" => read(method, params).map(|params| self.delta(params)),
            "thread/tokenUsage/updated" => read(method, params).map(|params| self.usage(params)),
            "hook/started" | "hook/completed" => read(method, params).map(|hook| self.hook(hook)),
            _ => Ok(Step::default()),
        };
        step.unwrap_or_else(failed)
    }

    /// Codex gets a text with these messages in this request.
    pub fn sent(&mut self, messages: RangeInclusive<u64>, request: u64) {
        self.given.add(messages, request);
    }

    /// Codex answers the request with the turn that the text belongs to.
    pub fn accepted(&mut self, request: u64, answer: Value) -> Step {
        let params: TurnParams = match read("turn/start", answer) {
            Ok(params) => params,
            Err(reason) => {
                self.given.refused(request);
                return self.start_again(reason);
            }
        };
        if !self.given.accepted(request, params.turn.id) {
            return self.start_again(NOT_TAKEN.to_owned());
        }
        let mut events = self.given.settled();
        if !events.is_empty() {
            events.extend(self.waiting());
        }
        reported(events)
    }

    pub fn refused(&mut self, request: u64, error: &str) -> Step {
        self.given.refused(request);
        self.start_again(format!(
            "Codex refused the message.\nSend the message again.\n{error}"
        ))
    }

    /// For a failure that Codex does not get over by itself.
    pub fn start_again(&self, reason: String) -> Step {
        let mut step = failed(reason);
        step.start_again = true;
        step.events.extend(self.waiting());
        step
    }

    pub fn is_at_work(&self) -> bool {
        !(self.running.is_empty() && self.given.is_done())
    }

    pub fn is_running(&self, turn: &str) -> bool {
        self.running.iter().any(|run| run.turn == turn)
    }

    /// A message that arrives when a turn ends gets the next turn, so Codex does not wait yet.
    pub fn waiting(&self) -> Option<Event> {
        (!self.is_at_work()).then_some(Event::Waiting)
    }

    fn started(&mut self, params: TurnParams) -> Step {
        self.running.push(Running {
            turn: params.turn.id.clone(),
            reported: None,
        });
        self.turn = Some(params.turn.id);
        Step::default()
    }

    fn completed(&mut self, TurnParams { turn }: TurnParams) -> Step {
        let ended = self.running.iter().position(|run| run.turn == turn.id);
        let reported_before = ended.and_then(|index| self.running.remove(index).reported);
        let has_all = self.given.ended(&turn.id);
        let signed_out = turn.error.as_ref().is_some_and(TurnError::signed_out);
        let mut step = Step {
            start_again: !has_all || signed_out,
            ..reported(self.given.settled())
        };
        if turn.status.as_deref() == Some("failed") {
            let reason = turn.error.map(TurnError::explain);
            let reason = reason.unwrap_or_else(|| "Codex failed and gave no reason".to_owned());
            if reported_before.as_ref() != Some(&reason) {
                step.events.push(Event::Failed(reason));
            }
        } else if !has_all {
            step.events.push(Event::Failed(NOT_TAKEN.to_owned()));
        }
        step.events.extend(self.waiting());
        step
    }

    /// Codex only tells that a hook has run. It does not say that it leaves out the message.
    fn hook(&mut self, params: HookParams) -> Step {
        if let Some(hook) = params.on_text() {
            self.given.hook(hook);
        }
        Step::default()
    }

    /// Errors that Codex retries on its own are not the end, so they are left out.
    fn error(&mut self, params: ErrorParams) -> Step {
        if params.will_retry {
            return Step::default();
        }
        let reason = params.error.explain();
        let mut running = self.running.iter_mut();
        if let Some(running) = running.find(|running| running.turn == params.turn_id) {
            running.reported = Some(reason.clone());
        }
        failed(reason)
    }

    fn item_started(&mut self, ItemParams { turn_id, item }: ItemParams) -> Step {
        let Item::UserMessage { client_id } = item else {
            return reported(item.started());
        };
        let Some(number) = client_id.and_then(|name| name.parse().ok()) else {
            return Step::default();
        };
        let has_all = self.given.noted(number, &turn_id);
        let mut step = reported(self.given.settled());
        if !has_all {
            step.events.push(Event::Failed(NOT_TAKEN.to_owned()));
            step.start_again = true;
        }
        step
    }

    fn item_completed(&mut self, ItemParams { item, .. }: ItemParams) -> Step {
        reported(match item {
            Item::AgentMessage { id, text } => self.answer.whole(id, text).into_iter().collect(),
            item => item.completed(),
        })
    }

    fn delta(&mut self, params: DeltaParams) -> Step {
        reported(vec![self.answer.piece(params.item_id, params.delta)])
    }

    /// Codex tells the totals of the whole thread. On resumption it also repeats those of an older
    /// turn.
    fn usage(&mut self, params: UsageParams) -> Step {
        if self.turn.as_ref() != Some(&params.turn_id) {
            return Step::default();
        }
        let TokenUsage { total, last } = params.token_usage;
        let before = self
            .counted
            .replace(total)
            .unwrap_or_else(|| total.since(last));
        let used = total.since(before);
        if used == Tokens::default() {
            return Step::default();
        }
        reported(vec![Event::Usage {
            input_tokens: used.input_tokens,
            output_tokens: used.output_tokens,
        }])
    }
}

impl Tokens {
    fn since(self, before: Self) -> Self {
        Self {
            input_tokens: self.input_tokens.saturating_sub(before.input_tokens),
            output_tokens: self.output_tokens.saturating_sub(before.output_tokens),
        }
    }
}

impl TurnError {
    fn signed_out(&self) -> bool {
        self.codex_error_info == "unauthorized"
            || self.codex_error_info.as_object().is_some_and(|kinds| {
                kinds
                    .values()
                    .any(|details| details["httpStatusCode"] == 401)
            })
    }

    fn explain(self) -> String {
        let signed_out = self.signed_out();
        let mut reason = self.message;
        if let Some(details) = self.additional_details {
            reason = format!("{reason}\n{details}");
        }
        if signed_out {
            reason = format!(
                "Codex could not sign in.\nRun \"codex login\" in a terminal, or check the key \
                 of your provider. Then send the message again.\n{reason}"
            );
        }
        reason
    }
}

/// Whether a notification belongs to another thread than this one, such as that of a sub-agent.
pub fn is_about_another(thread: Option<&str>, params: &Value) -> bool {
    let other = params["threadId"].as_str();
    other.is_some() && thread.is_some() && other != thread
}

pub fn read<Params: DeserializeOwned>(method: &str, params: Value) -> Result<Params, String> {
    serde_json::from_value(params)
        .map_err(|error| format!("EvoMix cannot read {method} of Codex: {error}"))
}
