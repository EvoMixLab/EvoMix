//! The lines of ACP: one JSON-RPC message each, with `"jsonrpc": "2.0"`.

use serde::Serialize;
use serde_json::{Value, json};

/// What Claude Code writes that the bridge can read so far.
pub enum Incoming {
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Notice {
        method: String,
        params: Value,
    },
    Answer {
        id: Value,
        outcome: Result<Value, Value>,
    },
}

/// None unless the line is a JSON-RPC 2.0 message that the bridge can read.
pub fn parse(line: &str) -> Option<Incoming> {
    let value: Value = serde_json::from_str(line).ok()?;
    if value["jsonrpc"] != "2.0" {
        return None;
    }
    if let Some(method) = value["method"].as_str() {
        let params = value.get("params").cloned().unwrap_or(Value::Null);
        let method = method.to_owned();
        return Some(match value.get("id") {
            None => Incoming::Notice { method, params },
            Some(id) => Incoming::Request {
                id: id.clone(),
                method,
                params,
            },
        });
    }
    let id = value.get("id")?.clone();
    let outcome = match (value.get("result"), value.get("error")) {
        (Some(result), None) => Ok(result.clone()),
        (None, Some(error)) => Err(error.clone()),
        _ => return None,
    };
    Some(Incoming::Answer { id, outcome })
}

/// The answer to a request of Claude Code, with the identifier that Claude Code gave it.
pub fn answer(id: &Value, result: &Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
}

pub fn refusal(id: &Value, code: i64, message: &str) -> String {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}).to_string()
}

pub fn request(id: u64, method: &str, params: &Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

/// A typed ACP value as JSON. It fails only for a path that is not valid UTF-8.
pub fn encode<T: Serialize>(value: &T) -> Result<Value, String> {
    serde_json::to_value(value)
        .map_err(|error| format!("EvoMix cannot write a message to Claude Code: {error}"))
}
