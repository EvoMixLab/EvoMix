use std::collections::HashMap;

use serde_json::Value;

/// The changes to files that Codex has begun, also those of its subagents, as it has reported them.
/// When it asks for one, it only names the call.
#[derive(Default)]
pub struct Calls(HashMap<Call, Value>);

/// The thread and the item.
type Call = (String, String);

impl Calls {
    /// Reads `item/started`.
    pub fn begin(&mut self, params: &Value) {
        if params["item"]["type"] == "fileChange"
            && let Some(call) = call(params)
        {
            self.0.insert(call, params["item"].clone());
        }
    }

    /// Reads `item/completed`.
    pub fn end(&mut self, params: &Value) {
        if let Some(call) = call(params) {
            self.0.remove(&call);
        }
    }

    /// No turn of this thread runs any more. Codex does not say of every call that it is done.
    pub fn end_all(&mut self, thread: &str) {
        self.0.retain(|(own, _), _| own != thread);
    }

    /// Null if Codex has not reported this call.
    pub fn item(&self, thread: &str, item: &str) -> Value {
        let call = (thread.to_owned(), item.to_owned());
        self.0.get(&call).cloned().unwrap_or_default()
    }
}

fn call(params: &Value) -> Option<Call> {
    let thread = params["threadId"].as_str()?;
    let item = params["item"]["id"].as_str()?;
    Some((thread.to_owned(), item.to_owned()))
}
