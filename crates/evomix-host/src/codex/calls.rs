use std::collections::HashMap;
use std::collections::hash_map::Entry;

use serde_json::{Value, json};

use crate::fields::Unclear;

const PROGRAM: &str = "commandExecution";
const CHANGE: &str = "fileChange";
const TOOL: &str = "mcpToolCall";

/// What Codex says about a call when it begins, and again when it ends.
const LASTING: [&str; 5] = ["command", "changes", "server", "tool", "arguments"];

/// What Codex reports in place of a secret in a command. When it asks for the command, it does not hide
/// the secret.
const SECRET: &str = "[REDACTED_SECRET]";

/// The tool calls that run, also those of subagents. When Codex asks for something, it often only names the
/// call, or not even that. It takes this name from the server of the model, so several calls can have the
/// same one.
#[derive(Default)]
pub struct Calls(HashMap<Name, Vec<Call>>);

#[derive(PartialEq, Eq, Hash)]
struct Name {
    thread: String,
    item: String,
    kind: String,
}

struct Call {
    item: Value,
    /// Whether Codex has reported that it begins. Otherwise only its request is known.
    is_reported: bool,
    is_asked: bool,
    /// The request by which the rules of a company let a person decide on it. Codex reports that it begins
    /// only after the yes, if at all.
    needs: Option<String>,
}

impl Calls {
    /// Reads `item/started`. If a command runs, Codex does not report that a second one with the same name
    /// begins in this turn. It does ask for it, if a person has to allow it.
    pub fn begin(&mut self, params: &Value) {
        let name = Name::of(params);
        let Some(name) = name.filter(|name| [PROGRAM, CHANGE, TOOL].contains(&&*name.kind)) else {
            return;
        };
        let item = &params["item"];
        let known = self.0.entry(name).or_default();
        let call = Call {
            item: item.clone(),
            is_reported: true,
            is_asked: false,
            needs: None,
        };
        let waits = |call: &&mut Call| call.needs.is_some() && hides(item, &call.item);
        let mut waiting: Vec<_> = known.iter_mut().filter(waits).collect();
        // Nobody can tell which of them begins, so all get these words.
        for call in &mut waiting {
            call.item["command"] = item["command"].clone();
        }
        let first = waiting.into_iter().next();
        match first {
            Some(waiting) => *waiting = call,
            None => known.push(call),
        }
    }

    /// Codex asks for a command. Other requests in this form are about a program that runs already.
    pub fn ask(&mut self, params: &Value) {
        let approval = params["approvalId"].as_str().map(str::to_owned);
        let needs = approval.filter(|_| params["kind"] == "humanCommand");
        let is_first = needs.is_some() || params["approvalId"].is_null();
        if !(is_first && params["networkApprovalContext"].is_null()) {
            return;
        }
        let mut item =
            json!({"id": params["itemId"], "type": PROGRAM, "command": params["command"]});
        let named = json!({"threadId": params["threadId"], "item": item});
        let Some(name) = Name::of(&named) else {
            return;
        };
        let known = self.0.entry(name).or_default();
        let waits = |call: &&mut Call| {
            !call.is_asked && call.process().is_none() && hides(&call.item, &item)
        };
        if let Some(call) = known.iter_mut().find(waits) {
            call.is_asked = true;
            return;
        }
        // Otherwise two calls of the same command would differ if Codex has hidden a secret in one.
        if let Some(same) = known.iter().find(|call| hides(&call.item, &item)) {
            item["command"] = same.item["command"].clone();
        }
        known.push(Call {
            item,
            is_reported: false,
            is_asked: true,
            needs,
        });
    }

    /// The command of this request never begins, and Codex does not say so.
    pub fn refuse(&mut self, thread: &str, request: &str) {
        self.0.retain(|name, calls| {
            let is_refused =
                |call: &Call| name.thread == thread && call.needs.as_deref() == Some(request);
            calls.retain(|call| !is_refused(call));
            !calls.is_empty()
        });
    }

    /// Reads `item/completed`, which Codex reports of every command. If nobody can tell which call this
    /// is, all of them stay, and [`Self::program`] knows none of them any more.
    pub fn end(&mut self, params: &Value) {
        let Some(Entry::Occupied(mut known)) = Name::of(params).map(|name| self.0.entry(name))
        else {
            return;
        };
        let ended = &params["item"];
        let calls = known.get_mut();
        let process = ended["processId"].as_str();
        if let Some(place) = place_of(calls, process, |call| call.can_be(ended)) {
            calls.remove(place);
        }
        if calls.is_empty() {
            known.remove();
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

    /// The changes to files of this call. Null if Codex has not reported them, or has different ones with
    /// this name.
    pub fn changes(&self, thread: &str, item: &str) -> Value {
        let change = self.find(thread, item, CHANGE, None);
        change.cloned().unwrap_or_default()
    }

    /// The command of this call that runs as this process. `None` if nobody can tell.
    pub fn program(&self, thread: &str, item: &str, process: &str) -> Option<&str> {
        self.find(thread, item, PROGRAM, Some(process))?["command"].as_str()
    }

    fn find(&self, thread: &str, item: &str, kind: &str, process: Option<&str>) -> Option<&Value> {
        let calls = self.0.get(&Name {
            thread: thread.to_owned(),
            item: item.to_owned(),
            kind: kind.to_owned(),
        })?;
        Some(&calls[place_of(calls, process, |_| true)?].item)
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
            let items = known.iter().map(|call| &call.item);
            let here = items.filter(|item| item["server"] == server);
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

impl Name {
    fn of(params: &Value) -> Option<Self> {
        let item = &params["item"];
        Some(Self {
            thread: params["threadId"].as_str()?.to_owned(),
            item: item["id"].as_str()?.to_owned(),
            kind: item["type"].as_str()?.to_owned(),
        })
    }
}

impl Call {
    fn process(&self) -> Option<&str> {
        self.item["processId"].as_str()
    }

    /// Whether Codex can have reported the end of this call like this.
    fn can_be(&self, ended: &Value) -> bool {
        if self.is_reported {
            is_same(&self.item, ended)
        } else {
            hides(ended, &self.item)
        }
    }
}

/// Where the call is that runs as this process. Codex only says which process a program is if nobody had to
/// allow it. Among the others, all that fit have to do the same.
fn place_of(calls: &[Call], process: Option<&str>, fits: impl Fn(&Call) -> bool) -> Option<usize> {
    let is_known = |call: &Call| process.is_some() && call.process() == process;
    let known = calls.iter().position(is_known);
    known.or_else(|| {
        let calls = calls.iter().enumerate();
        let mut others = calls.filter(|(_, call)| call.process().is_none() && fits(call));
        let (place, first) = others.next()?;
        let are_same = others.all(|(_, call)| is_same(&call.item, &first.item));
        are_same.then_some(place)
    })
}

fn is_same(one: &Value, other: &Value) -> bool {
    LASTING.iter().all(|field| one[*field] == other[*field])
}

/// Whether Codex can have reported the command in this request like this.
fn hides(reported: &Value, asked: &Value) -> bool {
    let (Some(reported), Some(asked)) = (reported["command"].as_str(), asked["command"].as_str())
    else {
        return false;
    };
    if !reported.contains(SECRET) {
        return reported == asked;
    }
    let mut real = asked.split_whitespace();
    let mut words = reported.split_whitespace();
    words.all(|word| real.next().is_some_and(|real| hides_in(word, real))) && real.next().is_none()
}

/// A secret is never longer than a word. In front of some, Codex writes `Bearer`, whatever the case was.
fn hides_in(word: &str, real: &str) -> bool {
    let Some((begin, end)) = word.rsplit_once(SECRET) else {
        let front = word.strip_suffix("Bearer").unwrap_or(word);
        let rest = real.strip_prefix(front);
        return rest.is_some_and(|rest| rest.eq_ignore_ascii_case(&word[front.len()..]));
    };
    let mut parts = begin.split(SECRET);
    let mut rest = real.strip_suffix(end);
    rest = rest.and_then(|rest| rest.strip_prefix(parts.next()?));
    for part in parts {
        rest = rest.and_then(|rest| Some(rest.split_once(part)?.1));
    }
    rest.is_some()
}
