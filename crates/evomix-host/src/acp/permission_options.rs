//! What a person can answer when Claude Code asks for a permission.

use agent_client_protocol::v1::schema::{
    Meta, PermissionOption, PermissionOptionId, PermissionOptionKind,
};
use serde_json::{Value, json};

use crate::acp::hook_types::PermissionRequestHook;
use crate::acp::permission_decisions::is_unsupported_ask_user;
use crate::acp::permissions::{
    ALLOW_EDITS, ALLOW_FOLDER, ALLOW_ONCE, ALLOW_SESSION, CHOICE_PREFIX, REJECT_AND_STOP,
    REJECT_ONCE, REJECT_WITH_REASON, SUGGESTION_META_KEY,
};

/// How its hooks call the mode in which Claude Code asks before each change.
const MANUAL: &str = "default";

pub fn permission_options(hook: &PermissionRequestHook) -> Vec<PermissionOption> {
    use PermissionOptionKind::{AllowOnce, RejectOnce};
    let (tool, input) = (hook.tool_name.as_str(), &hook.tool_input);
    let is_question = tool == "AskUserQuestion" && !is_unsupported_ask_user(tool, input);
    let mut options = if is_question {
        question_choices(input)
    } else {
        vec![option(ALLOW_ONCE, "Allow once", AllowOnce)]
    };
    if !is_question {
        options.extend(lasting_options(hook));
    }
    options.push(option(REJECT_ONCE, "Reject", RejectOnce));
    options.push(option(
        REJECT_WITH_REASON,
        "Reject with a reason",
        RejectOnce,
    ));
    if !is_question {
        options.push(option(
            REJECT_AND_STOP,
            "Reject and stop this turn",
            RejectOnce,
        ));
    }
    options
}

/// What counts until the session ends. Claude Code gets exactly what the client sees in `_meta`.
fn lasting_options(hook: &PermissionRequestHook) -> Vec<PermissionOption> {
    let suggestions = &hook.permission_suggestions;
    let is_plan = hook.tool_name == "ExitPlanMode";
    let rules = for_the_session(suggestions, is_allow_rule).filter(|_| !is_plan);
    let edits = if is_plan {
        // Claude Code suggests nothing here, but offers this in its own terminal.
        Some(vec![
            json!({"type": "setMode", "mode": "acceptEdits", "destination": "session"}),
        ])
    } else {
        // In another mode, Claude Code would ask more than before.
        let is_manual = hook.permission_mode.as_deref() == Some(MANUAL);
        for_the_session(suggestions, accepts_edits).filter(|_| is_manual)
    };
    let folders = for_the_session(suggestions, adds_folders);
    let added = folder_name(folders.as_deref());
    let all = [
        (ALLOW_SESSION, "Allow for this session", rules),
        (ALLOW_EDITS, "Allow all edits for this session", edits),
        (ALLOW_FOLDER, added.as_str(), folders),
    ];
    let options = all.into_iter().filter_map(|(id, name, updates)| {
        let meta = Meta::from_iter([(SUGGESTION_META_KEY.to_owned(), json!(updates?))]);
        Some(option(id, name, PermissionOptionKind::AllowAlways).meta(meta))
    });
    options.collect()
}

/// A client may show nothing else of it.
fn folder_name(updates: Option<&[Value]>) -> String {
    let updates = updates.unwrap_or_default().iter();
    let folders = updates.filter_map(|update| update["directories"].as_array());
    let folders: Vec<&str> = folders.flatten().filter_map(Value::as_str).collect();
    format!("Allow {} for this session", folders.join(" and "))
}

/// The suggestions that fit, without a trace in any settings file. `None` if there is none.
fn for_the_session(suggestions: &[Value], fits: fn(&Value) -> bool) -> Option<Vec<Value>> {
    let fitting = suggestions.iter().filter(|suggestion| fits(suggestion));
    let updates: Vec<Value> = fitting
        .cloned()
        .map(|mut update| {
            update["destination"] = json!("session");
            update
        })
        .collect();
    (!updates.is_empty()).then_some(updates)
}

fn is_allow_rule(suggestion: &Value) -> bool {
    suggestion["type"] == "addRules"
        && suggestion["behavior"] == "allow"
        && is_filled(&suggestion["rules"])
}

fn accepts_edits(suggestion: &Value) -> bool {
    suggestion["type"] == "setMode" && suggestion["mode"] == "acceptEdits"
}

fn adds_folders(suggestion: &Value) -> bool {
    suggestion["type"] == "addDirectories" && is_filled(&suggestion["directories"])
}

fn is_filled(list: &Value) -> bool {
    list.as_array().is_some_and(|list| !list.is_empty())
}

fn option(id: &str, name: &str, kind: PermissionOptionKind) -> PermissionOption {
    PermissionOption::new(
        PermissionOptionId::new(id.to_owned()),
        name.to_owned(),
        kind,
    )
}

fn question_choices(tool_input: &Value) -> Vec<PermissionOption> {
    let mut out = Vec::new();
    if let Some(options) = questions_of(tool_input)
        .and_then(|questions| questions.first())
        .and_then(|question| question.get("options"))
        .and_then(Value::as_array)
    {
        for (index, choice) in options.iter().enumerate() {
            if let Some(label) = choice.get("label").and_then(Value::as_str) {
                out.push(option(
                    &format!("{CHOICE_PREFIX}{index}"),
                    label,
                    PermissionOptionKind::AllowOnce,
                ));
            }
        }
    }
    out
}

pub(super) fn questions_of(tool_input: &Value) -> Option<&Vec<Value>> {
    tool_input.get("questions").and_then(Value::as_array)
}
