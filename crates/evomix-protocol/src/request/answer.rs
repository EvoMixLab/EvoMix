use std::ops::Not;

use serde::{Deserialize, Serialize};
use serde_json::Number;

/// What a person has decided.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Answer {
    /// The numbers are places in the list of grants. Without one, the yes counts only this time.
    Allow {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        grants: Vec<usize>,
    },
    Refuse {
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
        /// Whether the agent goes on with its turn.
        #[serde(default, skip_serializing_if = "Not::not")]
        goes_on: bool,
    },
    /// One for each question, in their order.
    Reply(Vec<Option<Value>>),
}

/// The answer to one question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Value {
    Choice {
        /// In the list of options.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        places: Vec<usize>,
        /// The person's own text.
        #[serde(skip_serializing_if = "Option::is_none")]
        own: Option<String>,
    },
    Text(String),
    /// A whole number of up to 64 bits is exact, also above 2^53.
    Number(Number),
    YesNo(bool),
    /// Only the agent gets a secret, and EvoMix does not keep it.
    Hidden,
}

/// Why a request ends without an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// Somebody has answered it somewhere else.
    Elsewhere,
    /// The agent does not need the answer any more.
    Over,
    /// A limit of the agent itself has passed.
    Expired,
}
