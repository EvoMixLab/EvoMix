use std::collections::HashMap;
use std::collections::hash_map::Entry;

use serde_json::Value;

use crate::fields::Unclear;

const PROGRAM: &str = "commandExecution";
const CHANGE: &str = "fileChange";
const TOOL: &str = "mcpToolCall";

/// What Codex says about a call when it begins, and again when it ends.
const LASTING: [&str; 5] = ["command", "changes", "server", "tool", "arguments"];

/// The tool calls that Codex has begun, also those of its subagents, as it has reported them. When it
/// asks for something, it often only names the call, or not even that. Codex takes this name from the
/// server of the model, so several calls can have the same one.
#[derive(Default)]
pub struct Calls(HashMap<Call, Vec<Value>>);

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
            let known = self.0.entry(call).or_default();
            if !known.iter().any(|known| is_same(known, item)) {
                known.push(item.clone());
            }
        }
    }

    /// Reads `item/completed`. If a command runs, Codex does not report that a second one with the same
    /// name begins in this turn, but it does report the end of both.
    pub fn end(&mut self, params: &Value) {
        let Some(call) = Call::of(params) else {
            return;
        };
        if let Entry::Occupied(mut known) = self.0.entry(call) {
            known
                .get_mut()
                .retain(|known| !is_same(known, &params["item"]));
            if known.get().is_empty() {
                known.remove();
            }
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
        match self.0.get(&call).map(Vec::as_slice) {
            Some([known]) => known.clone(),
            _ => Value::Null,
        }
    }

    /// The running calls of a tool with this input. Without a name, any tool fits. Fails if another tool of
    /// this server has the same name, because Codex only knows the last one then.
    pub fn of_tool(
        &self,
        thread: &str,
        server: &str,
        name: Option<&str>,
        input: &Value,
    ) -> Result<Vec<&Value>, Unclear> {
        let fits = |item: &&Value| {
            item["arguments"] == *input && name.is_none_or(|name| item["tool"] == name)
        };
        let mut running = Vec::new();
        for (call, known) in &self.0 {
            if call.thread != thread || call.kind != TOOL {
                continue;
            }
            let here = known.iter().filter(|item| item["server"] == server);
            if let Some(item) = here.clone().find(fits) {
                if here.count() > 1 {
                    return Err(Unclear::Double);
                }
                running.push(item);
            }
        }
        Ok(running)
    }
}

fn is_same(one: &Value, other: &Value) -> bool {
    LASTING.iter().all(|field| one[*field] == other[*field])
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
