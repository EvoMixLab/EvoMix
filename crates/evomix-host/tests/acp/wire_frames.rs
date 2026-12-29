//! Reads the JSON-RPC frames that the server wrote, in the order in which it wrote them.

use serde_json::Value;

use crate::TestResult;
use crate::wire_harness::WireClient;

pub(crate) fn written_frames(client: &WireClient) -> TestResult<Vec<Value>> {
    let lines = client.raw_lines();
    for line in &lines {
        assert!(
            !line.starts_with("INVALID_JSON"),
            "non-JSON line on wire: {line}"
        );
    }
    let frames = lines
        .iter()
        .map(|line| serde_json::from_str(line))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(frames)
}

pub(crate) fn has_method(frame: &Value, method: &str) -> bool {
    frame.get("method").and_then(Value::as_str) == Some(method)
}

pub(crate) fn session_update_indices(frames: &[Value]) -> Vec<usize> {
    frames
        .iter()
        .enumerate()
        .filter(|(_, frame)| has_method(frame, "session/update"))
        .map(|(index, _)| index)
        .collect()
}

/// Position of the successful response to the request `id`.
pub(crate) fn response_index(frames: &[Value], id: &Value) -> Option<usize> {
    frames
        .iter()
        .position(|frame| frame.get("id") == Some(id) && frame.get("result").is_some())
}

pub(crate) fn error_code(frame: &Value) -> Option<i64> {
    frame.pointer("/error/code").and_then(Value::as_i64)
}

pub(crate) fn error_session_id(frame: &Value) -> Option<&str> {
    frame
        .pointer("/error/data/sessionId")
        .and_then(Value::as_str)
}

pub(crate) fn offered_option_ids(permission: &Value) -> TestResult<Vec<&str>> {
    let options = permission["params"]["options"]
        .as_array()
        .ok_or("options array")?;
    Ok(options
        .iter()
        .filter_map(|option| option["optionId"].as_str())
        .collect())
}
