use std::cmp::Ordering;
use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Number;

use super::{About, Answer, Input, Question, Refusals, Request, Value};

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

/// Every whole number below 2^53 is exact as a float.
const WHOLE_FLOAT_LIMIT: f64 = 9_007_199_254_740_992.0;
/// 2^64, the first number above the largest 64-bit integer.
const TWO_POW_64: f64 = 18_446_744_073_709_551_616.0;
/// 2^63, the magnitude of the smallest 64-bit integer.
const TWO_POW_63: f64 = 9_223_372_036_854_775_808.0;

impl Request {
    /// The parts of an answer that the request does not offer or that do not fit it.
    /// An empty list means that the host can take the answer.
    pub fn misfits(&self, answer: &Answer) -> Vec<Misfit> {
        match (&self.about, answer) {
            (About::Terminal, _) => answer_misfit(What::NotOffered),
            (_, Answer::Refuse { reason, goes_on }) => {
                refusal_misfits(self.refusals, reason.as_deref(), *goes_on)
            }
            (About::Approval(approval), Answer::Allow { grants }) => {
                grant_misfits(approval.grants.len(), grants)
            }
            (About::Page { .. }, Answer::Allow { grants }) => grant_misfits(0, grants),
            (About::Questions { questions, .. }, Answer::Reply(values)) => {
                reply_misfits(questions, values)
            }
            _ => answer_misfit(What::NotOffered),
        }
    }
}

/// A refusal must be one of the ways the request offers, and a reason needs a way that takes one.
fn refusal_misfits(refusals: Refusals, reason: Option<&str>, goes_on: bool) -> Vec<Misfit> {
    let reason = reason.filter(|text| !text.is_empty());
    let way = if !goes_on {
        refusals.ends_turn
    } else if reason.is_some() {
        refusals.with_reason
    } else {
        refusals.goes_on
    };
    let reason_offered = reason.is_none() || refusals.with_reason;
    if way && reason_offered {
        Vec::new()
    } else {
        answer_misfit(What::NotOffered)
    }
}

/// Each grant is an index into the grants that the request offers.
fn grant_misfits(offered: usize, grants: &[usize]) -> Vec<Misfit> {
    if grants.iter().all(|&grant| grant < offered) {
        Vec::new()
    } else {
        answer_misfit(What::NotOffered)
    }
}

fn reply_misfits(questions: &[Question], values: &[Option<Value>]) -> Vec<Misfit> {
    let mut misfits = Vec::new();
    if values.len() > questions.len() {
        misfits.extend(answer_misfit(What::NotOffered));
    }
    for (number, question) in questions.iter().enumerate() {
        let value = values.get(number).and_then(Option::as_ref);
        if let Some(what) = question_what(question, value) {
            misfits.push(Misfit {
                question: Some(number),
                what,
            });
        }
    }
    misfits
}

/// A needed question without a value is missing. An optional one may stay empty.
fn question_what(question: &Question, value: Option<&Value>) -> Option<What> {
    match value {
        Some(value) if !is_blank(value) => input_what(&question.input, value),
        _ => question.is_needed.then_some(What::Missing),
    }
}

fn is_blank(value: &Value) -> bool {
    match value {
        Value::Text(text) => text.is_empty(),
        Value::Choice { places, own } => {
            places.is_empty() && own.as_deref().is_none_or(str::is_empty)
        }
        _ => false,
    }
}

fn input_what(input: &Input, value: &Value) -> Option<What> {
    match (input, value) {
        (Input::Choice { .. }, Value::Choice { places, own }) => {
            choice_what(input, places, own.as_deref())
        }
        (Input::Text { .. }, Value::Text(text)) => text_what(input, text),
        (Input::Number { .. }, Value::Number(number)) => number_what(input, number),
        (Input::YesNo { .. }, Value::YesNo(_)) => None,
        (Input::Number { .. }, _) => Some(What::NotANumber),
        _ => Some(What::NotOffered),
    }
}

/// Options must exist and, unless several are allowed, only one may be chosen.
fn choice_what(input: &Input, places: &[usize], own: Option<&str>) -> Option<What> {
    let Input::Choice {
        options,
        several,
        own_text,
        limits,
        ..
    } = input
    else {
        return Some(What::NotOffered);
    };
    let typed = own.is_some_and(|text| !text.is_empty());
    if (typed && !*own_text) || places.iter().any(|&place| place >= options.len()) {
        return Some(What::NotOffered);
    }
    // A written answer is the last option, so it counts as one more choice.
    let entries = places.len() + usize::from(typed);
    if entries > 1 && !*several {
        return Some(What::TooMany);
    }
    let distinct = places.iter().collect::<BTreeSet<_>>().len();
    let chosen = (distinct + usize::from(typed)) as u64;
    if limits.least.is_some_and(|least| chosen < least) {
        Some(What::TooFew)
    } else if limits.most.is_some_and(|most| chosen > most) {
        Some(What::TooMany)
    } else {
        None
    }
}

fn text_what(input: &Input, text: &str) -> Option<What> {
    let Input::Text { limits, .. } = input else {
        return Some(What::NotOffered);
    };
    let characters = text.chars().count() as u64;
    if limits.least.is_some_and(|least| characters < least) {
        Some(What::TooShort)
    } else if limits.most.is_some_and(|most| characters > most) {
        Some(What::TooLong)
    } else {
        None
    }
}

fn number_what(input: &Input, number: &Number) -> Option<What> {
    let Input::Number {
        whole, least, most, ..
    } = input
    else {
        return Some(What::NotOffered);
    };
    if *whole && !is_whole(number) {
        Some(What::NotWhole)
    } else if let Some(what) = beyond_64_bits(number) {
        Some(what)
    } else if least
        .as_ref()
        .is_some_and(|least| compare(number, least) == Some(Ordering::Less))
    {
        Some(What::TooSmall)
    } else if most
        .as_ref()
        .is_some_and(|most| compare(number, most) == Some(Ordering::Greater))
    {
        Some(What::TooBig)
    } else {
        None
    }
}

/// Integers beyond 64 bits arrive as rounded floats, so only floats below 2^53 count as whole.
fn is_whole(number: &Number) -> bool {
    integer(number).is_some()
        || number
            .as_f64()
            .is_some_and(|value| value.fract() == 0.0 && value.abs() < WHOLE_FLOAT_LIMIT)
}

/// A number beyond 64 bits is not kept exactly, so it is too big or too small, whatever the bounds.
fn beyond_64_bits(number: &Number) -> Option<What> {
    if integer(number).is_some() {
        return None;
    }
    let value = number.as_f64()?;
    if value >= TWO_POW_64 {
        Some(What::TooBig)
    } else if value <= -TWO_POW_63 {
        Some(What::TooSmall)
    } else {
        None
    }
}

fn integer(number: &Number) -> Option<i128> {
    number
        .as_i64()
        .map(i128::from)
        .or_else(|| number.as_u64().map(i128::from))
}

/// Two integers are compared exactly, and anything else as floats.
fn compare(number: &Number, bound: &Number) -> Option<Ordering> {
    match (integer(number), integer(bound)) {
        (Some(left), Some(right)) => Some(left.cmp(&right)),
        _ => number.as_f64()?.partial_cmp(&bound.as_f64()?),
    }
}

fn answer_misfit(what: What) -> Vec<Misfit> {
    vec![Misfit {
        question: None,
        what,
    }]
}

#[cfg(test)]
mod tests;
