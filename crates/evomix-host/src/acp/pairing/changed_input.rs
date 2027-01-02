//! A permission request whose input is not the one of any call: a `PreToolUse` hook of the person can change the input
//! after ours has seen it, and the request does not name its call.

use std::collections::hash_map::RandomState;

use serde_json::Value;

use super::digest::{InputDigest, request_fields, unchanged_fields};

/// Finds the call that the request belongs to: the one with the most fields that stayed the same.
///
/// `calls` are the unfinished ones of the same tool, each with its place and the digest of its input. Two different
/// inputs that fit equally well give nothing, because a wrong call would show the question and its answer.
pub(super) fn closest<'calls, Place>(
    hasher: &RandomState,
    request: &Value,
    calls: impl Iterator<Item = (Place, &'calls InputDigest)>,
) -> Option<Place> {
    let fields = request_fields(hasher, request);
    let calls: Vec<_> = calls
        .map(|(place, input)| (unchanged_fields(&fields, input), input, place))
        .collect();
    let most = calls.iter().map(|(unchanged, _, _)| *unchanged).max()?;
    let mut best = calls
        .into_iter()
        .filter(|(unchanged, _, _)| *unchanged == most);
    let (_, input, place) = best.next()?;
    best.all(|(_, other, _)| other == input).then_some(place)
}
