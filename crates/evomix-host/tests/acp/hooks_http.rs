//! The loopback server of a session: its address, its settings file, and when both go away.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

use evomix_host::acp::permissions::{INVALID_REQUEST_MESSAGE, PERMISSION_UNREADABLE_MESSAGE};
use evomix_host::acp::settings::{HOOK_EVENTS, build_settings_json};
use evomix_host::acp::{HookEvent, HookReceiver};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::TestResult;
use crate::http_client::{path_of, raw_http, raw_http_unread_body};
use crate::mock_session::lock;
use crate::permission_hook::{PostedHook, decision_of, denied};
use crate::receiver_setup::{LONG_EXPIRY, ReceiverSetup};

fn token_of(receiver: &HookReceiver) -> TestResult<String> {
    let url = receiver.hook_url("PreToolUse");
    url.split("/hook/")
        .nth(1)
        .and_then(|tail| tail.split('/').next())
        .map(str::to_owned)
        .ok_or_else(|| "hook url missing token".into())
}

fn assert_only_owner_has_access(settings_path: &Path) -> TestResult {
    let mode_of =
        |path: &Path| std::fs::metadata(path).map(|metadata| metadata.permissions().mode() & 0o777);
    assert!(settings_path.starts_with(std::env::temp_dir()));
    assert_eq!(mode_of(settings_path)?, 0o600);
    let folder = settings_path.parent().ok_or("no parent")?;
    assert_eq!(mode_of(folder)?, 0o700);
    Ok(())
}

/// Checks that the settings file sends every event to the URL that the receiver serves for it.
fn assert_settings_name_every_url(receiver: &HookReceiver, base: &str) -> TestResult {
    let on_disk = std::fs::read_to_string(receiver.settings_path())?;
    let on_disk: Value = serde_json::from_str(&on_disk)?;
    let options = receiver
        .settings_path()
        .with_file_name("session-start.curl");
    assert_eq!(on_disk, build_settings_json(base, LONG_EXPIRY, &options)?);
    for event in HOOK_EVENTS {
        let url = format!("{base}/{event}");
        let handler = &on_disk["hooks"][event][0]["hooks"][0];
        if event == "SessionStart" {
            let options = std::fs::read_to_string(&options)?;
            assert!(
                options.contains(&format!("url = \"{url}\"")),
                "SessionStart bridge posts to session URL"
            );
        } else {
            assert_eq!(handler["url"].as_str(), Some(url.as_str()));
        }
        assert_eq!(receiver.hook_url(event), url);
    }
    Ok(())
}

#[tokio::test]
async fn settings_and_urls_use_128_bit_token_loopback_and_private_file() -> TestResult {
    let first = ReceiverSetup::start("s-a", LONG_EXPIRY).await?.receiver;
    let second = ReceiverSetup::start("s-b", LONG_EXPIRY).await?.receiver;
    assert_ne!(first.port(), 0);
    assert_eq!(first.port(), first.port());

    let token = token_of(&first)?;
    assert_eq!(token.len(), 32, "128-bit token encoded as 32 hex chars");
    assert!(
        token
            .chars()
            .all(|digit| digit.is_ascii_hexdigit() && !digit.is_ascii_uppercase())
    );
    assert_ne!(
        token,
        token_of(&second)?,
        "tokens must be per-session random"
    );

    let base = format!("http://127.0.0.1:{}/hook/{token}", first.port());
    assert_eq!(first.hook_url("Stop"), format!("{base}/Stop"));
    assert_only_owner_has_access(first.settings_path())?;
    assert_settings_name_every_url(&first, &base)
}

#[tokio::test]
async fn a_hook_connection_is_closed_after_its_response() -> TestResult {
    let setup = ReceiverSetup::start("s-close", LONG_EXPIRY).await?;
    let wrong_token = "c".repeat(32);
    let mut stream = TcpStream::connect(("127.0.0.1", setup.receiver.port())).await?;
    let request = format!(
        "POST /hook/{wrong_token}/PreToolUse HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}"
    );
    stream.write_all(request.as_bytes()).await?;
    let mut reply = Vec::new();
    let read = tokio::time::timeout(Duration::from_secs(3), stream.read_to_end(&mut reply)).await;
    let Ok(read) = read else {
        return Err("the hook connection stayed open after its response".into());
    };
    read?;
    let text = String::from_utf8_lossy(&reply).to_ascii_lowercase();
    assert!(text.starts_with("http/1.1 404"), "{text}");
    assert!(text.contains("connection: close"), "{text}");
    Ok(())
}

#[tokio::test]
async fn wrong_token_wrong_path_and_wrong_method_never_change_state() -> TestResult {
    let setup = ReceiverSetup::start("s-sec", LONG_EXPIRY).await?;
    let receiver = &setup.receiver;
    let port = receiver.port();
    let token = token_of(receiver)?;
    let wrong_token = if token.starts_with('a') { "b" } else { "a" }.repeat(32);

    let permission =
        json!({"session_id": "s-sec", "tool_name": "Bash", "tool_input": {"command": "ls"}});
    let pre_tool = json!({"tool_name": "Bash", "tool_use_id": "toolu_x"});
    for (path, body) in [
        (
            format!("/hook/{wrong_token}/PermissionRequest"),
            &permission,
        ),
        (format!("/hook/{wrong_token}/PreToolUse"), &pre_tool),
        (format!("/hook/{token}/NotAnEvent"), &permission),
        (format!("/hook/{token}/PreToolUse/extra"), &permission),
        ("/".to_owned(), &permission),
        ("/hook".to_owned(), &permission),
    ] {
        let reply = raw_http(port, "POST", &path, Some(body)).await?;
        assert_eq!(reply.status, 404, "{path}");
    }
    for event in ["PreToolUse", "PermissionRequest"] {
        let reply = raw_http(port, "GET", &format!("/hook/{token}/{event}"), None).await?;
        assert!(reply.status >= 400, "GET must not trigger {event}");
    }

    assert_eq!(receiver.pending_permission_count(), 0);
    assert!(!receiver.is_closed());
    Ok(())
}

#[tokio::test]
async fn malformed_permission_request_is_denied_with_a_request_reason() -> TestResult {
    let setup = ReceiverSetup::start("acp-live", LONG_EXPIRY).await?;
    let reply = setup
        .post("PermissionRequest", &json!({"tool_name": ""}))
        .await?;
    assert_eq!(reply.status, 200);
    let decision = reply.json()?;
    let behavior = &decision["hookSpecificOutput"]["decision"];
    assert_eq!(behavior["behavior"], json!("deny"));
    assert_eq!(behavior["message"], json!("Invalid permission request"));
    Ok(())
}

#[tokio::test]
async fn permission_request_without_an_input_object_is_denied_and_never_forwarded() -> TestResult {
    let setup = ReceiverSetup::start("s-no-input", LONG_EXPIRY).await?;
    let url = setup.receiver.hook_url("PermissionRequest");
    for body in [
        json!({"tool_name": "Bash"}),
        json!({"tool_name": "Bash", "tool_input": null}),
        json!({"tool_name": "Bash", "tool_input": "ls"}),
    ] {
        let reply = PostedHook::post(url.clone(), body.clone())
            .reply_within(Duration::from_millis(500))
            .await?;
        assert_eq!(
            decision_of(&reply)?,
            denied("Invalid permission request"),
            "{body}"
        );
    }
    assert!(
        setup.mock.sent_permissions().is_empty(),
        "no request without an input object reaches the client"
    );
    Ok(())
}

#[tokio::test]
async fn wrong_token_is_refused_before_a_large_body_is_buffered() -> TestResult {
    // Larger than the receiver's body limit, so buffering before the token check would answer 413.
    const OVER_LIMIT_BYTES: usize = 33 * 1024 * 1024;
    let setup = ReceiverSetup::start("s-big", LONG_EXPIRY).await?;
    let token = token_of(&setup.receiver)?;
    let wrong_token = if token.starts_with('a') { "b" } else { "a" }.repeat(32);
    let path = format!("/hook/{wrong_token}/PermissionRequest");
    let reply =
        raw_http_unread_body(setup.receiver.port(), &path, vec![b' '; OVER_LIMIT_BYTES]).await?;
    assert_eq!(
        reply.status, 404,
        "a wrong token is refused without reading the body"
    );
    Ok(())
}

/// Waits until nothing accepts on `port`, because the listener task stops asynchronously after `close`.
async fn assert_listener_stops(port: u16) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("listener on port {port} still accepts 2 s after close").into());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    Ok(())
}

#[tokio::test]
async fn close_and_drop_remove_settings_and_stop_listener() -> TestResult {
    let direct = ReceiverSetup::start("s-close", LONG_EXPIRY).await?;
    let settings_path = direct.receiver.settings_path().to_path_buf();
    let folder = settings_path.parent().ok_or("folder")?.to_path_buf();
    let port = direct.receiver.port();

    direct.receiver.close();
    assert!(direct.receiver.is_closed());
    assert!(!settings_path.exists(), "settings file deleted on close");
    assert!(!folder.exists(), "temp settings dir removed on close");
    assert_listener_stops(port).await?;
    drop(direct);

    let dropped = ReceiverSetup::start("s-drop", LONG_EXPIRY).await?;
    let settings_path = dropped.receiver.settings_path().to_path_buf();
    let folder = settings_path.parent().ok_or("folder")?.to_path_buf();
    let port = dropped.receiver.port();
    drop(dropped);
    assert!(!settings_path.exists(), "settings removed on last drop");
    assert!(!folder.exists());
    assert_listener_stops(port).await?;

    let closed_twice = ReceiverSetup::start("s-idem", Duration::from_secs(60)).await?;
    closed_twice.receiver.close();
    closed_twice.receiver.close();
    assert!(!closed_twice.receiver.settings_path().exists());
    Ok(())
}

#[tokio::test]
async fn oversized_permission_request_is_denied_and_shown_as_a_failed_tool_call() -> TestResult {
    // Larger than the receiver's body limit, so the body is refused before it is parsed.
    const OVER_LIMIT_BYTES: usize = 33 * 1024 * 1024;
    let setup = ReceiverSetup::start("s-huge-permission", LONG_EXPIRY).await?;
    let path = path_of(&setup.receiver.hook_url("PermissionRequest"))?;
    let reply =
        raw_http_unread_body(setup.receiver.port(), &path, vec![b' '; OVER_LIMIT_BYTES]).await?;
    assert_eq!(decision_of(&reply)?, denied(PERMISSION_UNREADABLE_MESSAGE));
    assert!(
        setup.mock.sent_permissions().is_empty(),
        "an unreadable request never reaches the client"
    );
    let failed = failed_tool_calls(&setup).await?;
    assert_eq!(
        failed.len(),
        1,
        "the refusal is shown once, as a failed tool call"
    );
    assert_eq!(
        failed[0]["content"][0]["content"]["text"],
        json!(PERMISSION_UNREADABLE_MESSAGE)
    );
    Ok(())
}

/// Failed tool calls the client has received; the update forwarder runs as a task, so this waits briefly.
async fn failed_tool_calls(setup: &ReceiverSetup) -> TestResult<Vec<Value>> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        let failed: Vec<Value> = lock(&setup.mock.updates)
            .iter()
            .map(serde_json::to_value)
            .collect::<Result<Vec<Value>, _>>()?
            .into_iter()
            .filter(|update| update.get("status") == Some(&json!("failed")))
            .collect();
        if !failed.is_empty() || tokio::time::Instant::now() >= deadline {
            return Ok(failed);
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn invalid_permission_request_is_denied_and_shown_as_failed() -> TestResult {
    let setup = ReceiverSetup::start("s-no-tool-name", LONG_EXPIRY).await?;
    let hook = setup.post_permission("", json!({"command": "ls"}), json!([]));
    assert_eq!(hook.decision().await?, denied(INVALID_REQUEST_MESSAGE));
    assert!(
        setup.mock.sent_permissions().is_empty(),
        "an invalid request never reaches the client"
    );
    let failed = failed_tool_calls(&setup).await?;
    assert_eq!(
        failed.len(),
        1,
        "the refusal is shown once, as a failed tool call"
    );
    assert_eq!(
        failed[0]["content"][0]["content"]["text"],
        json!(INVALID_REQUEST_MESSAGE)
    );
    Ok(())
}

#[tokio::test]
async fn oversized_non_permission_hook_is_refused_and_recorded_as_fault() -> TestResult {
    const OVER_LIMIT_BYTES: usize = 33 * 1024 * 1024;
    let setup = ReceiverSetup::start("s-huge-stop", LONG_EXPIRY).await?;
    let path = path_of(&setup.receiver.hook_url("Stop"))?;
    let reply =
        raw_http_unread_body(setup.receiver.port(), &path, vec![b' '; OVER_LIMIT_BYTES]).await?;
    assert_eq!(reply.status, 413);
    assert!(
        setup
            .events
            .fault_reason()
            .is_some_and(|reason| reason.contains("Stop")),
        "a dropped Stop hook is recorded as a session fault that names it"
    );
    Ok(())
}

#[tokio::test]
async fn non_object_hook_body_is_refused_and_recorded_as_fault() -> TestResult {
    let setup = ReceiverSetup::start("s-array-body", LONG_EXPIRY).await?;
    let reply = setup.post("Stop", &json!([1, 2, 3])).await?;
    assert_eq!(reply.status, 400);
    assert!(
        setup
            .events
            .fault_reason()
            .is_some_and(|reason| reason.contains("Stop")),
        "a dropped Stop hook is recorded as a session fault that names it"
    );
    Ok(())
}

#[tokio::test]
async fn pre_tool_use_without_a_tool_use_id_is_refused_and_announces_nothing() -> TestResult {
    let setup = ReceiverSetup::start("s-no-tool-id", LONG_EXPIRY).await?;
    let body = json!({
        "session_id": "s-no-tool-id", "hook_event_name": "PreToolUse",
        "tool_name": "Bash", "tool_input": {"command": "ls"}
    });
    let reply = setup.post("PreToolUse", &body).await?;
    assert_eq!(
        reply.status, 400,
        "a PreToolUse without its id cannot be paired"
    );
    assert!(
        lock(&setup.mock.updates).is_empty(),
        "no tool_call is announced for it"
    );
    assert!(
        setup
            .events
            .fault_reason()
            .is_some_and(|reason| reason.contains("PreToolUse")),
        "a refused PreToolUse is recorded as a session fault that names it"
    );
    Ok(())
}

#[tokio::test]
async fn user_prompt_submit_is_answered_at_once_and_reaches_the_stream() -> TestResult {
    let mut setup = ReceiverSetup::start("s-prompt", LONG_EXPIRY).await?;
    let body = json!({
        "session_id": "s-prompt", "hook_event_name": "UserPromptSubmit",
        "prompt": "hello", "prompt_id": "p-1"
    });
    let reply = setup.post("UserPromptSubmit", &body).await?;
    assert_eq!(reply.status, 200);
    assert_eq!(serde_json::from_slice::<Value>(&reply.body)?, json!({}));
    let HookEvent::UserPromptSubmit(hook) = setup.events.try_recv()? else {
        return Err("a UserPromptSubmit event is queued".into());
    };
    assert_eq!(hook.prompt_id.as_deref(), Some("p-1"));
    assert_eq!(hook.prompt.as_deref(), Some("hello"));
    Ok(())
}
