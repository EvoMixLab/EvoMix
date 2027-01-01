use serde::{Deserialize, Serialize};

/// A part of an answer that does not fit its request. The host keeps the request open then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Misfit {
    /// The question that the part is about, or `None` when the whole answer does not fit.
    pub question: Option<usize>,
    pub what: What,
}

/// Why a part of an answer does not fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    NotOffered,
    Missing,
    NotANumber,
    NotWhole,
    TooSmall,
    TooBig,
    TooFew,
    TooMany,
    TooShort,
    TooLong,
}
