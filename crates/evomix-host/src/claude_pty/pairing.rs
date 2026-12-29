//! Tells which `PreToolUse` call a `PermissionRequest` is about.

use serde_json::Value;

/// The same JSON with the keys of every object in order, so that two inputs that differ only in
/// the order of their keys look the same.
pub fn canonical(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by_key(|(key, _)| *key);
            let sorted = entries
                .into_iter()
                .map(|(key, value)| (key.clone(), canonical(value)))
                .collect();
            Value::Object(sorted)
        }
        Value::Array(items) => Value::Array(items.iter().map(canonical).collect()),
        other => other.clone(),
    }
}

/// What pairs a `PreToolUse` call with its `PermissionRequest`: the tool and its input, with the
/// keys of every object in order.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PairingKey {
    tool: String,
    input: String,
}

impl PairingKey {
    pub fn new(tool_name: &str, tool_input: &Value) -> Self {
        Self {
            tool: tool_name.to_owned(),
            input: canonical(tool_input).to_string(),
        }
    }
}
