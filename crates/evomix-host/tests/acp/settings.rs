use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use evomix_host::acp::settings::{
    DEFAULT_APPROVAL_EXPIRY_SECS, HOOK_EVENTS, PERMISSION_TIMEOUT_MARGIN_SECS, TempSettings,
    build_settings_json, hook_timeout_secs, resolve_curl_path,
};
use evomix_host::acp::token::{random_hex, random_uuid_v4};
use serde_json::{Value, json};

use crate::TestResult;

fn handler_for<'a>(settings: &'a Value, event: &str) -> TestResult<&'a Value> {
    settings
        .get("hooks")
        .and_then(|hooks| hooks.get(event))
        .and_then(|groups| groups.as_array())
        .and_then(|groups| groups.first())
        .and_then(|group| group.get("hooks"))
        .and_then(|handlers| handlers.as_array())
        .and_then(|handlers| handlers.first())
        .ok_or_else(|| format!("missing handler for {event}").into())
}

/// `TMPDIR` can be any folder, so its path can have characters that mean something to a shell.
#[test]
fn a_shell_finds_the_options_of_curl_whatever_their_path_is() -> TestResult {
    for path in ["/tmp/it's/a b", "/tmp/$HOME `id` \"x\" '\\''"] {
        let base = "http://127.0.0.1:1/hook/token";
        let settings = build_settings_json(base, Duration::from_secs(1), Path::new(path))?;
        let command = handler_for(&settings, "SessionStart")?["command"].as_str();
        let print = format!("printf '%s\\n' {}", command.ok_or("no command")?);
        let words = Command::new("/bin/sh").args(["-c", &print]).output()?;
        let words = String::from_utf8(words.stdout)?;
        assert_eq!(
            words.lines().skip(1).collect::<Vec<_>>(),
            ["-q", "-K", path]
        );
    }
    Ok(())
}

/// Every event without a timeout, an `onFailure` or a bridge of its own.
const PLAIN_HTTP_EVENTS: [&str; 10] = [
    "PreToolUse",
    "PostToolUse",
    "PostToolUseFailure",
    "PermissionDenied",
    "MessageDisplay",
    "Stop",
    "StopFailure",
    "SubagentStart",
    "SubagentStop",
    "UserPromptSubmit",
];

fn assert_plain_http_hook(settings: &Value, event: &str, url: &str) -> TestResult {
    let group = &settings["hooks"][event][0];
    assert!(
        group.get("matcher").is_none() || group["matcher"] == Value::Null,
        "http group has no matcher filter"
    );
    let handler = handler_for(settings, event)?;
    assert_eq!(handler.get("type").and_then(Value::as_str), Some("http"));
    assert_eq!(handler.get("url").and_then(Value::as_str), Some(url));
    assert_eq!(handler.get("timeout").and_then(Value::as_u64), Some(10));
    assert!(
        handler.get("onFailure").is_none(),
        "{event} must not set onFailure"
    );
    assert!(handler.get("command").is_none());
    Ok(())
}

/// Without an answer, a tool must not run. A question of a server can go to the terminal instead.
fn assert_what_waits_for_a_person(settings: &Value) -> TestResult {
    for (event, on_failure) in [
        ("PermissionRequest", json!("block")),
        ("Elicitation", Value::Null),
    ] {
        let handler = handler_for(settings, event)?;
        assert_eq!(handler["type"], json!("http"), "{event}");
        assert_eq!(handler["onFailure"], on_failure, "{event}");
        assert_eq!(handler["timeout"], json!(1860), "{event}");
    }
    assert_eq!(PERMISSION_TIMEOUT_MARGIN_SECS, 60);
    Ok(())
}

/// Checks the only `SessionStart` handler, and returns the command that it runs.
fn session_start_command(settings: &Value) -> TestResult<&str> {
    let group = &settings["hooks"]["SessionStart"][0];
    assert_eq!(group["matcher"], json!(""));
    let handlers = group["hooks"]
        .as_array()
        .ok_or("SessionStart handlers array")?;
    assert_eq!(handlers.len(), 1);
    let bridge = &handlers[0];
    assert_eq!(bridge["type"], json!("command"));
    assert_eq!(bridge["timeout"], json!(10));
    assert!(bridge.get("onFailure").is_none());
    assert!(bridge.get("url").is_none());
    bridge["command"]
        .as_str()
        .ok_or_else(|| "bridge command string".into())
}

#[test]
fn settings_json_uses_thirteen_http_hooks_and_one_session_start_curl_bridge() -> TestResult {
    let base = "http://127.0.0.1:51234/hook/0123456789abcdef0123456789abcdef";
    let options = Path::new("/tmp/evomix hooks/session-start.curl");
    let expiry = Duration::from_secs(DEFAULT_APPROVAL_EXPIRY_SECS);
    let settings = build_settings_json(base, expiry, options)?;
    let hooks = settings
        .get("hooks")
        .and_then(Value::as_object)
        .ok_or("no hooks object")?;
    assert_eq!(
        hooks.len(),
        14,
        "13 http hooks + 1 SessionStart bridge, Notification omitted"
    );
    assert!(
        hooks.get("Notification").is_none(),
        "Notification hook must not be configured"
    );
    assert_eq!(hooks.len(), HOOK_EVENTS.len());

    for event in PLAIN_HTTP_EVENTS {
        assert_plain_http_hook(&settings, event, &format!("{base}/{event}"))?;
    }
    assert_what_waits_for_a_person(&settings)?;

    let curl = resolve_curl_path()?;
    assert_eq!(
        session_start_command(&settings)?,
        format!("{} -q -K '{}'", curl.display(), options.display()),
        "`-q` keeps the person's own curl options out only as the first argument"
    );
    assert!(
        curl.is_absolute() && curl.is_file(),
        "resolved curl path is an existing absolute executable"
    );
    let session_start_timeout = hook_timeout_secs("SessionStart", Duration::from_secs(999));
    assert_eq!(session_start_timeout, 10);
    Ok(())
}

#[test]
fn settings_list_only_the_hook_address_for_the_sandbox_and_do_not_switch_it_on() -> TestResult {
    let base = "http://127.0.0.1:51234/hook/0123456789abcdef0123456789abcdef";
    let options = Path::new("/tmp/session-start.curl");
    let settings = build_settings_json(base, Duration::from_secs(60), options)?;
    assert_eq!(
        settings["sandbox"],
        json!({"network": {"allowedDomains": ["127.0.0.1:51234"]}})
    );
    Ok(())
}

#[test]
fn permission_timeout_tracks_configured_expiry_and_zero_means_no_expiry() -> TestResult {
    for event in ["PermissionRequest", "Elicitation"] {
        assert_eq!(hook_timeout_secs(event, Duration::from_secs(5)), 65);
        assert_eq!(hook_timeout_secs(event, Duration::ZERO), 2_000_000);
    }
    assert_eq!(hook_timeout_secs("Interrupt", Duration::from_secs(5)), 30);
    assert_eq!(hook_timeout_secs("PreToolUse", Duration::from_secs(5)), 10);
    assert_eq!(
        hook_timeout_secs("SessionStart", Duration::from_secs(5)),
        10
    );
    let base = "http://127.0.0.1:51234/hook/0123456789abcdef0123456789abcdef";
    let options = Path::new("/tmp/session-start.curl");
    let settings = build_settings_json(base, Duration::ZERO, options)?;
    assert_eq!(
        handler_for(&settings, "PermissionRequest")?["timeout"],
        json!(2_000_000)
    );
    Ok(())
}

#[test]
fn temp_settings_are_private_and_removed_on_drop() -> TestResult {
    let base = "http://127.0.0.1:40001/hook/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let settings = TempSettings::write(base, Duration::from_secs(120))?;
    let path = settings.settings_path().to_path_buf();
    let dir = path
        .parent()
        .ok_or("settings has no parent dir")?
        .to_path_buf();

    assert_eq!(dir.parent(), Some(std::env::temp_dir().as_path()));
    assert_eq!(
        path.file_name().and_then(|name| name.to_str()),
        Some("settings.json")
    );
    assert!(!path.to_string_lossy().contains("/.claude/"));

    let dir_mode = std::fs::metadata(&dir)?.permissions().mode() & 0o777;
    let file_mode = std::fs::metadata(&path)?.permissions().mode() & 0o777;
    assert_eq!(dir_mode, 0o700, "temp dir must be 0700");
    assert_eq!(file_mode, 0o600, "settings file must be 0600");

    let on_disk: Value = serde_json::from_str(&std::fs::read_to_string(&path)?)?;
    let options = dir.join("session-start.curl");
    assert_eq!(
        on_disk,
        build_settings_json(base, Duration::from_secs(120), &options)?
    );

    drop(settings);
    assert!(!path.exists(), "settings file removed on drop");
    assert!(!dir.exists(), "temp dir removed on drop");
    Ok(())
}

#[test]
fn random_tokens_and_uuids_are_well_formed_and_distinct() -> TestResult {
    let first = random_hex()?;
    let second = random_hex()?;
    assert_eq!(first.len(), 32);
    assert!(
        first
            .chars()
            .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase())
    );
    assert_ne!(first, second);

    let uuid_one = random_uuid_v4()?;
    let uuid_two = random_uuid_v4()?;
    assert_ne!(uuid_one, uuid_two);
    let parts: Vec<&str> = uuid_one.split('-').collect();
    assert_eq!(
        parts.iter().map(|part| part.len()).collect::<Vec<_>>(),
        vec![8, 4, 4, 4, 12]
    );
    assert!(
        parts
            .iter()
            .all(|part| part.chars().all(|ch| ch.is_ascii_hexdigit()))
    );
    assert_eq!(parts[2].as_bytes().first().copied(), Some(b'4'));
    assert!(matches!(
        parts[3].as_bytes().first().copied(),
        Some(b'8' | b'9' | b'a' | b'b')
    ));
    Ok(())
}
