use agent_client_protocol::v1::schema::{Meta, StopReason};
use serde_json::{Value, json};

use crate::acp::driver::DriverError;
use crate::acp::hook_types::HookEvent;

mod resource;

pub use resource::format_prompt_text;
pub(crate) use resource::{
    foreign_resource_host, has_empty_resource_path, has_removed_path_character,
    has_unreadable_resource_path,
};

/// Successful end of one prompt turn.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnOutcome {
    pub stop_reason: StopReason,
    pub meta: Option<Meta>,
    /// The turn this answer ends; it never reaches the client.
    prompt_id: Option<String>,
}

impl TurnOutcome {
    pub fn new(stop_reason: StopReason) -> Self {
        Self {
            stop_reason,
            meta: None,
            prompt_id: None,
        }
    }

    pub fn end_turn() -> Self {
        Self::new(StopReason::EndTurn)
    }

    pub fn cancelled() -> Self {
        Self::new(StopReason::Cancelled)
    }

    pub fn refusal() -> Self {
        Self::new(StopReason::Refusal)
    }

    pub fn max_tokens() -> Self {
        Self::new(StopReason::MaxTokens)
    }

    pub fn meta(mut self, meta: Meta) -> Self {
        self.meta = Some(meta);
        self
    }

    /// Names the turn that this answer ends, so only the open calls of that turn are closed with it.
    pub fn with_prompt_id(mut self, prompt_id: impl Into<String>) -> Self {
        self.prompt_id = Some(prompt_id.into());
        self
    }

    pub(crate) fn prompt_id(&self) -> Option<&str> {
        self.prompt_id.as_deref()
    }
}

/// Mutually exclusive turn-end signals from Claude Code hooks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnEndSignal {
    Stop {
        last_assistant_message: Option<String>,
    },
    StopFailure {
        error: String,
        error_details: Option<String>,
        last_assistant_message: Option<String>,
    },
    Interrupt {
        source: String,
        reason: String,
        via: Option<String>,
    },
}

impl TurnEndSignal {
    pub fn from_hook(event: &HookEvent) -> Option<Self> {
        match event {
            HookEvent::Stop(hook) => Some(Self::Stop {
                last_assistant_message: hook.last_assistant_message.clone(),
            }),
            HookEvent::StopFailure(hook) => Some(Self::StopFailure {
                error: hook.error.clone(),
                error_details: hook.error_details.clone(),
                last_assistant_message: hook.last_assistant_message.clone(),
            }),
            HookEvent::Interrupt(hook) => Some(Self::Interrupt {
                source: hook.source.clone(),
                reason: hook.reason.clone(),
                via: hook.via.clone(),
            }),
            _ => None,
        }
    }
}

/// Maps a turn-end signal to an ACP `stopReason` or model error per the specification table.
pub fn map_turn_end(
    signal: &TurnEndSignal,
    client_cancelled: bool,
) -> Result<TurnOutcome, DriverError> {
    if client_cancelled {
        return Ok(TurnOutcome::cancelled());
    }
    match signal {
        TurnEndSignal::Stop { .. } => Ok(TurnOutcome::end_turn()),
        TurnEndSignal::StopFailure {
            error,
            error_details,
            last_assistant_message,
        } => {
            if error == "max_output_tokens" {
                return Ok(TurnOutcome::max_tokens());
            }
            let detail =
                first_non_empty([error_details.as_deref(), last_assistant_message.as_deref()])
                    .unwrap_or("");
            Err(DriverError::model_error(error, detail))
        }
        TurnEndSignal::Interrupt {
            source,
            reason,
            via: _,
        } => match (source.as_str(), reason.as_str()) {
            (_, "rewind") => Ok(TurnOutcome::cancelled().meta(rewind_meta())),
            // Only the system's own denial refuses: a user's Esc during an open question reports the same reason.
            ("system", "permission_denied") => Ok(TurnOutcome::refusal()),
            _ => Ok(TurnOutcome::cancelled()),
        },
    }
}

fn first_non_empty(values: [Option<&str>; 2]) -> Option<&str> {
    values.into_iter().flatten().find(|value| !value.is_empty())
}

/// Metadata helper for rewind interruption info.
pub fn rewind_meta() -> Meta {
    match json!({ "evomix/interrupted": "rewind" }) {
        Value::Object(entries) => entries,
        _ => Meta::new(),
    }
}
