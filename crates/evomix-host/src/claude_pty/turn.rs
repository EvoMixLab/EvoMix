//! How a turn of Claude Code ends, and what is still open when it does.

use std::collections::HashSet;

use serde::Deserialize;

/// The `StopFailure` hook: Claude Code ended the turn with an error.
#[derive(Debug, Clone, Deserialize)]
pub struct StopFailure {
    /// What kind of error it was, such as `rate_limit` or `max_output_tokens`.
    pub error: String,
    /// What Claude Code adds about the error, when it adds anything, such as `429 Too Many
    /// Requests`.
    #[serde(default)]
    pub error_details: Option<String>,
    /// The error text that Claude Code shows in the conversation, such as `API Error: Rate limit
    /// reached`. Unlike `Stop`, it is not what the assistant wrote.
    #[serde(default)]
    pub last_assistant_message: Option<String>,
}

impl StopFailure {
    /// What the person is told about the error: what Claude Code adds about it, or else the error
    /// text it shows, as the specification's `data.detail` says.
    fn detail(&self) -> Option<String> {
        let details = self
            .error_details
            .as_deref()
            .filter(|text| !text.is_empty());
        let last = self
            .last_assistant_message
            .as_deref()
            .filter(|text| !text.is_empty());
        details.or(last).map(str::to_owned)
    }
}

/// The `Interrupt` hook: something stopped the turn.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Interrupt {
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub via: Option<String>,
}

/// How the turn ended, as the answer to ACP `session/prompt` says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnEnd {
    /// The turn finished: `stopReason: "end_turn"`.
    EndTurn,
    /// The model reached its output token limit: `stopReason: "max_tokens"`.
    MaxTokens,
    /// The turn was cancelled: `stopReason: "cancelled"`. `rewind` is set when the person rewound
    /// or edited an earlier prompt in Claude Code's own terminal.
    Cancelled { rewind: bool },
    /// The turn stopped because an action was refused: `stopReason: "refusal"`.
    Refusal,
    /// The turn failed with an error, which becomes a JSON-RPC error on `session/prompt`, unless
    /// the client is cancelling.
    Failed {
        kind: String,
        detail: Option<String>,
    },
}

/// One turn of a Claude Code session: whether a cancel is on its way, and the tools that are open.
#[derive(Default)]
pub struct Turn {
    cancelled: bool,
    /// The tool calls that started and have not ended, in the order that they started.
    open: Vec<String>,
    /// The tool calls that ended in this turn. The transcript may lag behind the hooks, so a late
    /// `tool_use` line must not open a call that already finished.
    finished: HashSet<String>,
}

impl Turn {
    /// A new prompt starts, and the cancel of an earlier turn no longer counts. The tools of the
    /// earlier turn are forgotten: the adapter closed what was still open when that turn ended.
    pub fn start(&mut self) {
        self.cancelled = false;
        self.open.clear();
        self.finished.clear();
    }

    /// The client asked to cancel the turn, with `session/cancel` or `$/cancel_request`.
    pub fn cancel(&mut self) {
        self.cancelled = true;
    }

    /// Whether a cancel is on its way.
    pub fn cancelling(&self) -> bool {
        self.cancelled
    }

    /// The `Stop` hook: Claude Code finished the turn.
    pub fn stop(&mut self) -> TurnEnd {
        if self.cancelled {
            TurnEnd::Cancelled { rewind: false }
        } else {
            TurnEnd::EndTurn
        }
    }

    /// The `StopFailure` hook: the turn ended with an error. A turn that the client is cancelling
    /// ends as cancelled, so that a cancel never shows up as an error.
    pub fn stop_failure(&mut self, failure: &StopFailure) -> TurnEnd {
        if self.cancelled {
            return TurnEnd::Cancelled { rewind: false };
        }
        if failure.error == "max_output_tokens" {
            return TurnEnd::MaxTokens;
        }
        TurnEnd::Failed {
            kind: failure.error.clone(),
            detail: failure.detail(),
        }
    }

    /// The `Interrupt` hook: the turn was interrupted. Only an interruption that is not a cancel
    /// can be a refusal.
    pub fn interrupt(&mut self, interrupt: &Interrupt) -> TurnEnd {
        let reason = interrupt.reason.as_deref().unwrap_or_default();
        if reason == "rewind" {
            return TurnEnd::Cancelled { rewind: true };
        }
        if self.cancelled || reason == "stop" {
            return TurnEnd::Cancelled { rewind: false };
        }
        if reason == "permission_denied" {
            return TurnEnd::Refusal;
        }
        TurnEnd::Cancelled { rewind: false }
    }

    /// A tool call became known, as from `PreToolUse` or a `tool_use` line.
    pub fn tool_started(&mut self, id: &str) {
        if self.finished.contains(id) || self.open.iter().any(|open| open == id) {
            return;
        }
        self.open.push(id.to_owned());
    }

    /// A tool call ended, with a result or a failure.
    pub fn tool_finished(&mut self, id: &str) {
        self.open.retain(|open| open != id);
        self.finished.insert(id.to_owned());
    }

    /// The tool calls that started and have not ended yet, in the order that they started, so that
    /// a turn that ends can close them instead of leaving them spinning.
    pub fn unfinished_tools(&self) -> Vec<String> {
        self.open.clone()
    }
}
