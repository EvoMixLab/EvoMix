//! A permission request whose input is not the one of any call: a `PreToolUse` hook of the person can change the input
//! after ours has seen it, and the request does not name its call.

use serde_json::Value;

/// Finds the call that the request belongs to: the one with the most fields that stayed the same.
///
/// `calls` are the unfinished ones of the same tool, each with its place and its input as JSON. Two different inputs that
/// fit equally well give nothing, because a wrong call would show the question and its answer.
pub(super) fn closest<'calls, Place>(
    request: &Value,
    calls: impl Iterator<Item = (Place, &'calls str)>,
) -> Option<Place> {
    let calls: Vec<_> = calls
        .map(|(place, input)| (unchanged_fields(request, input), input, place))
        .collect();
    let most = calls.iter().map(|(unchanged, _, _)| *unchanged).max()?;
    let mut best = calls
        .into_iter()
        .filter(|(unchanged, _, _)| *unchanged == most);
    let (_, input, place) = best.next()?;
    best.all(|(_, other, _)| other == input).then_some(place)
}

fn unchanged_fields(request: &Value, input: &str) -> usize {
    let input: Value = serde_json::from_str(input).unwrap_or_default();
    let fields = request.as_object().into_iter().flatten();
    fields
        .filter(|(name, value)| input.get(name) == Some(value))
        .count()
}
