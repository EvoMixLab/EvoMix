//! The answer of a client to `elicitation/create`.

use agent_client_protocol::Error as AcpError;
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::acp::permissions::{INVALID_OUTCOME_MESSAGE, extract_refusal_reason, message_for};

pub(super) enum FormAnswer {
    Accept(Map<String, Value>),
    /// Each with the reason of the person.
    Decline(Option<String>),
    Cancel(Option<String>),
}

/// Raw, because the types of the SDK round big numbers.
#[derive(Deserialize)]
struct Answer {
    action: String,
    content: Option<Map<String, Value>>,
    #[serde(rename = "_meta")]
    meta: Option<Map<String, Value>>,
}

/// Fails with what the agent reads then.
pub(super) fn read_answer(result: Result<Value, AcpError>) -> Result<FormAnswer, &'static str> {
    let answer = result.map_err(|error| message_for(&error))?;
    let answer = Answer::deserialize(answer).map_err(|_| unreadable())?;
    let reason = extract_refusal_reason(answer.meta.as_ref());
    match answer.action.as_str() {
        "accept" => Ok(FormAnswer::Accept(answer.content.unwrap_or_default())),
        "decline" => Ok(FormAnswer::Decline(reason)),
        "cancel" => Ok(FormAnswer::Cancel(reason)),
        _ => Err(unreadable()),
    }
}

/// The log does not have the answer, because that can be what a person has written.
fn unreadable() -> &'static str {
    tracing::warn!("the client has answered a form in a way that EvoMix cannot read");
    INVALID_OUTCOME_MESSAGE
}
