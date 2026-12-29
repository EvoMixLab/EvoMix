//! What Codex tells about its turns.

use std::collections::HashSet;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::items::Item;
use super::message::failed;
use crate::{Event, Step};

/// What is known about the turns of this run.
#[derive(Default)]
pub struct Turns {
    /// The turn that started last.
    turn: Option<String>,
    running: bool,
    reported: Option<String>,
    /// The messages that arrived in pieces and are not finished yet.
    streamed: HashSet<String>,
    /// The tokens of the thread that were already reported, or that older turns used.
    counted: Option<Tokens>,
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
    error: TurnError,
    will_retry: bool,
}

#[derive(Deserialize)]
struct ItemParams {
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
        let other = params["threadId"].as_str();
        if other.is_some() && thread.is_some() && other != thread {
            return Step::default();
        }
        let events = match method {
            "turn/started" => read(method, params).map(|params| self.started(params)),
            "turn/completed" => read(method, params).map(|params| self.completed(params)),
            "error" => read(method, params).map(|params| self.error(params)),
            "item/started" => read(method, params).map(|ItemParams { item }| item.started()),
            "item/completed" => {
                read(method, params).map(|ItemParams { item }| item.completed(&mut self.streamed))
            }
            "item/agentMessage/delta" => read(method, params).map(|params| self.delta(params)),
            "thread/tokenUsage/updated" => read(method, params).map(|params| self.usage(params)),
            _ => Ok(Vec::new()),
        };
        match events {
            Ok(events) => Step {
                events,
                ..Step::default()
            },
            Err(reason) => failed(reason),
        }
    }

    /// Codex did not take a message. A running turn goes on, and otherwise Codex waits.
    pub fn refused(&mut self, error: &str) -> Step {
        let mut step = failed(format!("Codex refused the message: {error}"));
        if !self.running {
            step.events.push(Event::Waiting);
        }
        step
    }

    fn started(&mut self, params: TurnParams) -> Vec<Event> {
        self.turn = Some(params.turn.id);
        self.running = true;
        self.reported = None;
        Vec::new()
    }

    fn completed(&mut self, params: TurnParams) -> Vec<Event> {
        self.running = false;
        let mut events = Vec::new();
        if params.turn.status.as_deref() == Some("failed") {
            let reason = params.turn.error.map(TurnError::explain);
            let reason = reason.unwrap_or_else(|| "Codex failed and gave no reason".to_owned());
            if self.reported.as_ref() != Some(&reason) {
                events.push(Event::Failed(reason));
            }
        }
        events.push(Event::Waiting);
        events
    }

    /// Errors that Codex retries on its own are not the end, so they are left out.
    fn error(&mut self, params: ErrorParams) -> Vec<Event> {
        if params.will_retry {
            return Vec::new();
        }
        let reason = params.error.explain();
        self.reported = Some(reason.clone());
        vec![Event::Failed(reason)]
    }

    fn delta(&mut self, params: DeltaParams) -> Vec<Event> {
        self.streamed.insert(params.item_id);
        vec![Event::Text(params.delta)]
    }

    /// Codex tells the totals of the whole thread. On resumption it also repeats those of an older
    /// turn.
    fn usage(&mut self, params: UsageParams) -> Vec<Event> {
        if self.turn.as_ref() != Some(&params.turn_id) {
            return Vec::new();
        }
        let TokenUsage { total, last } = params.token_usage;
        let before = self
            .counted
            .replace(total)
            .unwrap_or_else(|| total.since(last));
        let used = total.since(before);
        if used == Tokens::default() {
            return Vec::new();
        }
        vec![Event::Usage {
            input_tokens: used.input_tokens,
            output_tokens: used.output_tokens,
        }]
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
    fn explain(self) -> String {
        let signed_out = self.codex_error_info == "unauthorized"
            || self.codex_error_info.as_object().is_some_and(|kinds| {
                kinds
                    .values()
                    .any(|details| details["httpStatusCode"] == 401)
            });
        let mut reason = self.message;
        if let Some(details) = self.additional_details {
            reason = format!("{reason}\n{details}");
        }
        if signed_out {
            reason.push_str(
                "\nCheck that Codex is signed in, for example with `codex login`, \
                 or that the key of its provider is right.",
            );
        }
        reason
    }
}

fn read<Params: DeserializeOwned>(method: &str, params: Value) -> Result<Params, String> {
    serde_json::from_value(params)
        .map_err(|error| format!("EvoMix cannot read {method} of Codex: {error}"))
}
