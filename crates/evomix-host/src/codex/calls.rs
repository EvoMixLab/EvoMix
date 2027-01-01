use std::collections::HashMap;

use serde_json::Value;

const PROGRAM: &str = "commandExecution";
const CHANGE: &str = "fileChange";
const TOOL: &str = "mcpToolCall";

/// The tool calls that Codex has begun, also those of its subagents, as it has reported them. When it
/// asks for something, it often only names the call, or not even that.
#[derive(Default)]
pub struct Calls(HashMap<Call, Value>);

#[derive(PartialEq, Eq, Hash)]
struct Call {
    thread: String,
    item: String,
    kind: String,
}

impl Calls {
    /// Reads `item/started`.
    pub fn begin(&mut self, params: &Value) {
        let call = Call::of(params);
        if let Some(call) = call.filter(|call| [PROGRAM, CHANGE, TOOL].contains(&&*call.kind)) {
            let item = &params["item"];
            let known = self.0.entry(call).or_insert_with(|| item.clone());
            if known != item {
                // Codex takes the name from the server of the model, so a request could mean either one.
                *known = Value::Null;
            }
        }
    }

    /// Reads `item/completed`.
    pub fn end(&mut self, params: &Value) {
        if let Some(call) = Call::of(params) {
            self.0.remove(&call);
        }
    }

    /// No turn of this thread runs any more. Codex does not say of every tool that it is done, and the
    /// next call with the same input would look the same. Of changes it does not say so if the turn was
    /// interrupted.
    pub fn end_turn(&mut self, thread: &str, was_interrupted: bool) {
        self.0.retain(|call, _| {
            let is_over = call.kind == TOOL || was_interrupted && call.kind == CHANGE;
            call.thread != thread || !is_over
        });
    }

    /// The changes to files of this call. Null if Codex has not reported them, or has two with this name.
    pub fn changes(&self, thread: &str, item: &str) -> Value {
        self.item(thread, item, CHANGE)
    }

    /// The program that this call runs. Null if Codex has not reported it, or has two with this name.
    pub fn program(&self, thread: &str, item: &str) -> Value {
        self.item(thread, item, PROGRAM)
    }

    fn item(&self, thread: &str, item: &str, kind: &str) -> Value {
        let call = Call {
            thread: thread.to_owned(),
            item: item.to_owned(),
            kind: kind.to_owned(),
        };
        self.0.get(&call).cloned().unwrap_or_default()
    }

    /// The running calls of a tool with this input. Without a name, any tool fits.
    pub fn of_tool(
        &self,
        thread: &str,
        server: &str,
        name: Option<&str>,
        input: &Value,
    ) -> Vec<&Value> {
        let fitting = self.0.iter().filter(|(call, item)| {
            call.thread == thread
                && call.kind == TOOL
                && item["server"] == server
                && item["arguments"] == *input
                && name.is_none_or(|name| item["tool"] == name)
        });
        fitting.map(|(_, item)| item).collect()
    }
}

impl Call {
    fn of(params: &Value) -> Option<Self> {
        let item = &params["item"];
        Some(Self {
            thread: params["threadId"].as_str()?.to_owned(),
            item: item["id"].as_str()?.to_owned(),
            kind: item["type"].as_str()?.to_owned(),
        })
    }
}
