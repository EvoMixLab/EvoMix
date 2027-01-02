//! What a person can allow until the session ends: everything that Claude Code suggests.

use agent_client_protocol::v1::schema::{PermissionOptionKind, RequestPermissionResponse};
use evomix_host::acp::hook_types::PermissionRequestHook;
use evomix_host::acp::permissions::{
    DEFAULT_DENY_MESSAGE, INVALID_OPTION_MESSAGE, decision_from_response, deny_decision,
};
use serde_json::{Map, Value, json};

use crate::TestResult;
use crate::mock_driver::MockDriver;
use crate::permission_context::{allow_rule, asking, context_for, context_of, selected_response};
use crate::permission_hook::{PostedHook, denied};
use crate::wire_session::WireSession;

fn edits() -> Value {
    json!({"type": "setMode", "mode": "acceptEdits", "destination": "session"})
}

fn folder() -> Value {
    json!({"type": "addDirectories", "directories": ["/home/notes"], "destination": "session"})
}

/// The rule of `allow_rule`, which Claude Code wants to keep in a file.
fn rule() -> Value {
    json!({"type": "addRules", "rules": [{"toolName": "Bash", "ruleContent": "ls *"}],
        "behavior": "allow", "destination": "session"})
}

/// The options that count until the session ends, each with what Claude Code gets for it.
fn lasting(hook: PermissionRequestHook) -> Value {
    let context = context_of(hook);
    let all = context.options.iter().map(|option| {
        let id = option.option_id.0.to_string();
        let updates = context.lasting_updates(&id);
        let is_lasting = option.kind == PermissionOptionKind::AllowAlways;
        assert_eq!(updates.is_some(), is_lasting, "{id}");
        (id, updates)
    });
    let lasting = all.filter_map(|(id, updates)| Some((id, json!(updates?))));
    Value::Object(lasting.collect::<Map<_, _>>())
}

#[test]
fn everything_that_claude_code_suggests_has_its_option() {
    let mut saved = folder();
    saved["destination"] = json!("localSettings");
    let deny = json!({"type": "addRules", "rules": [{"toolName": "Bash"}], "behavior": "deny",
        "destination": "session"});
    let all =
        json!({"allow-session": [rule()], "allow-edits": [edits()], "allow-folder": [folder()]});
    let cases = [
        (vec![], json!({})),
        (vec![edits()], json!({"allow-edits": [edits()]})),
        (vec![folder(), edits(), allow_rule(), deny], all),
        (vec![saved], json!({"allow-folder": [folder()]})),
        (
            vec![
                json!({"type": "setMode", "mode": "bypassPermissions", "destination": "session"}),
                json!({"type": "addDirectories", "directories": [], "destination": "session"}),
                json!({"type": "addRules", "rules": [], "behavior": "allow"}),
                json!("acceptEdits"),
                Value::Null,
            ],
            json!({}),
        ),
    ];
    for (suggestions, offered) in cases {
        let hook = asking("Bash", json!({"command": "ls"}), suggestions.clone());
        assert_eq!(lasting(hook), offered, "{suggestions:?}");
    }
}

/// Some clients show nothing else of it.
#[test]
fn the_option_for_folders_names_them() {
    let two = json!({"type": "addDirectories", "directories": ["/home/notes", "/tmp"]});
    let context = context_of(asking("Read", json!({}), vec![two]));
    let mut names = context.options.iter().map(|option| option.name.as_str());
    assert!(
        names.any(|name| name == "Allow /home/notes and /tmp for this session"),
        "{:?}",
        context.options
    );
}

/// In auto mode, for example, Claude Code would ask more than before.
#[test]
fn all_edits_are_only_offered_in_the_manual_mode() {
    for mode in [None, Some("auto"), Some("plan"), Some("acceptEdits")] {
        let hook = PermissionRequestHook {
            permission_mode: mode.map(str::to_owned),
            ..asking("Write", json!({}), vec![edits(), folder()])
        };
        assert_eq!(
            lasting(hook),
            json!({"allow-folder": [folder()]}),
            "{mode:?}"
        );
    }
}

/// Claude Code suggests nothing with a plan, but its own terminal offers this.
#[test]
fn all_edits_are_offered_with_every_plan() {
    for suggestions in [vec![], vec![allow_rule()]] {
        let hook = PermissionRequestHook {
            permission_mode: Some("plan".to_owned()),
            ..asking("ExitPlanMode", json!({"plan": "x"}), suggestions)
        };
        assert_eq!(lasting(hook), json!({"allow-edits": [edits()]}));
    }
}

fn answer(option: &str, others: Value) -> RequestPermissionResponse {
    selected_response(option).meta(Map::from_iter([("evomix/alsoAllow".to_owned(), others)]))
}

#[test]
fn several_permissions_become_one_answer() {
    let input = json!({"command": "mkdir /home/notes/a && ls"});
    let context = context_for("Bash", input, vec![folder(), edits(), allow_rule()]);
    let all = json!([rule(), edits(), folder()]);
    let cases = [
        (
            "allow-session",
            json!(["allow-edits", "allow-folder"]),
            all.clone(),
        ),
        (
            "allow-folder",
            json!(["allow-session", "allow-edits"]),
            all.clone(),
        ),
        (
            "allow-once",
            json!([
                "allow-folder",
                "allow-edits",
                "allow-session",
                "allow-folder"
            ]),
            all,
        ),
        ("allow-folder", json!([]), json!([folder()])),
        ("allow-folder", Value::Null, json!([folder()])),
    ];
    for (option, others, updates) in cases {
        let name = format!("{option} with {others}");
        let decision = decision_from_response(&answer(option, others), &context);
        let expected = json!({"behavior": "allow", "updatedPermissions": updates});
        assert_eq!(decision, expected, "{name}");
    }
    let once = decision_from_response(&answer("allow-once", json!([])), &context);
    assert_eq!(once, json!({"behavior": "allow"}));
}

#[test]
fn one_wrong_name_refuses_the_whole_answer() {
    let context = context_for("Write", json!({}), vec![edits()]);
    for others in [
        json!(["allow-folder"]),
        json!(["allow-edits", "allow-folder"]),
        json!(["allow-once"]),
        json!(["reject-once"]),
        json!(["allow-edits", 7]),
        json!("allow-edits"),
        json!({"allow-edits": true}),
    ] {
        for option in ["allow-once", "allow-edits"] {
            let decision = decision_from_response(&answer(option, others.clone()), &context);
            assert_eq!(
                decision,
                denied(INVALID_OPTION_MESSAGE),
                "{option}, {others}"
            );
        }
    }
}

#[test]
fn a_refusal_stays_as_it_is() {
    let context = context_for("Write", json!({}), vec![edits()]);
    for others in [json!(["allow-edits"]), json!(["allow-folder"])] {
        for (option, message, ends_turn) in [
            ("reject-once", DEFAULT_DENY_MESSAGE, false),
            ("reject-with-reason", "Use pnpm", false),
            ("reject-and-stop", "Use pnpm", true),
        ] {
            let meta = json!({"evomix/alsoAllow": others, "evomix/reason": "Use pnpm"});
            let response = selected_response(option).meta(meta.as_object().cloned());
            assert_eq!(
                decision_from_response(&response, &context),
                deny_decision(message, ends_turn),
                "{option}, {others}"
            );
        }
    }
}

#[tokio::test]
async fn a_folder_and_all_edits_reach_claude_code_together() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let body = json!({"session_id": "s", "cwd": "/work", "permission_mode": "default",
        "tool_name": "Write", "tool_input": {"file_path": "/home/notes/a", "content": "a"},
        "permission_suggestions": [edits(), folder()]});
    let hook = PostedHook::post(session.record.hook_url("PermissionRequest")?, body);
    let asked = session.client.next_permission_request().await?;
    let result = json!({"outcome": {"outcome": "selected", "optionId": "allow-edits"},
        "_meta": {"evomix/alsoAllow": ["allow-folder"]}});
    session.client.respond(asked["id"].clone(), result).await?;
    let expected = json!({"behavior": "allow", "updatedPermissions": [edits(), folder()]});
    assert_eq!(hook.decision().await?, expected);
    session.client.shutdown_and_join().await??;
    Ok(())
}
