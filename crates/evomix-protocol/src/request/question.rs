use std::ops::Not;

use serde::{Deserialize, Serialize};
use serde_json::Number;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub text: String,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub is_needed: bool,
    pub input: Input,
}

/// What an answer looks like. The limits and what is there at first come from the one that asks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Input {
    Choice {
        options: Vec<Choice>,
        #[serde(default, skip_serializing_if = "Not::not")]
        several: bool,
        /// People can write an answer of their own instead.
        #[serde(default, skip_serializing_if = "Not::not")]
        own_text: bool,
        #[serde(default, skip_serializing_if = "Limits::is_empty")]
        limits: Limits,
        /// Places in the list of options.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        preset: Vec<usize>,
    },
    Text {
        #[serde(default, skip_serializing_if = "Not::not")]
        secret: bool,
        /// What the text should look like, such as "email" or "date".
        #[serde(skip_serializing_if = "Option::is_none")]
        form: Option<String>,
        #[serde(default, skip_serializing_if = "Limits::is_empty")]
        limits: Limits,
        #[serde(skip_serializing_if = "Option::is_none")]
        preset: Option<String>,
    },
    Number {
        #[serde(default, skip_serializing_if = "Not::not")]
        whole: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        least: Option<Number>,
        #[serde(skip_serializing_if = "Option::is_none")]
        most: Option<Number>,
        #[serde(skip_serializing_if = "Option::is_none")]
        preset: Option<Number>,
    },
    YesNo {
        #[serde(skip_serializing_if = "Option::is_none")]
        preset: Option<bool>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    /// A text that shows what the option means, such as a sketch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}

/// Of chosen options, or of characters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub least: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub most: Option<u64>,
}

impl Limits {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}
