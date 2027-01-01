//! Which content blocks `session/prompt` accepts, and what the driver receives.

use std::sync::{Arc, Mutex};

use agent_client_protocol::v1::schema::ContentBlock;
use evomix_host::acp::TurnOutcome;
use evomix_host::acp::turn::format_prompt_text;
use serde_json::json;

use crate::TestResult;
use crate::mock_driver::MockDriver;
use crate::mock_session::lock;
use crate::wire_frames::{error_code, error_session_id};
use crate::wire_harness::WireClient;
use crate::wire_session::{WireSession, text_prompt};

/// The blocks of each prompt, and the text that they turn into.
type CapturedPrompts = Arc<Mutex<Vec<(Vec<ContentBlock>, String)>>>;

fn capturing_driver(captured: &CapturedPrompts) -> Arc<MockDriver> {
    let sink = captured.clone();
    MockDriver::with_prompt(move |_ctx, _index, blocks| {
        let text = format_prompt_text(&blocks);
        lock(&sink).push((blocks, text));
        Box::pin(async move { Ok(TurnOutcome::end_turn()) })
    })
}

fn assert_captured_prompt(captured: &CapturedPrompts) {
    let prompts = lock(captured);
    assert_eq!(prompts.len(), 1);
    let (blocks, text) = &prompts[0];
    assert_eq!(text, "read this\n/tmp/notes.md\nthanks");
    assert!(!text.contains('@'));
    assert_eq!(
        blocks.len(),
        3,
        "original ContentBlock vector passed through to driver"
    );
}

async fn assert_unsupported_blocks_are_rejected(session: &WireSession) -> TestResult {
    let unsupported = [
        json!({"type": "image", "data": "AAAA", "mimeType": "image/png"}),
        json!({"type": "audio", "data": "AAAA", "mimeType": "audio/wav"}),
        json!({"type": "resource", "resource": {"uri": "file:///tmp/a", "text": "embedded"}}),
    ];
    for block in unsupported {
        let reply = session
            .client
            .call(
                "session/prompt",
                json!({"sessionId": session.id, "prompt": [block]}),
            )
            .await?;
        assert_eq!(error_code(&reply), Some(-32602), "{reply}");
    }
    Ok(())
}

async fn assert_refused_prompts_are_rejected_with_the_reason(session: &WireSession) -> TestResult {
    for text in ["!ls", "\u{200b}/clear", "/", "   "] {
        let reply = session
            .client
            .call("session/prompt", text_prompt(&session.id, text))
            .await?;
        assert_eq!(error_code(&reply), Some(-32602), "{text:?}: {reply}");
        let message = reply
            .pointer("/error/message")
            .and_then(|message| message.as_str());
        assert!(
            message.is_some_and(|message| message.starts_with("prompt refused: ")),
            "{text:?}: {reply}"
        );
    }
    Ok(())
}

/// A path whose escapes do not decode to UTF-8 has no text to name it with, so the prompt is refused.
async fn assert_links_with_unreadable_paths_are_refused(session: &WireSession) -> TestResult {
    for uri in ["file:///tmp/%FF.md", "file:///tmp/a%C3.md"] {
        let blocks = json!([{"type": "resource_link", "uri": uri, "name": "a"}]);
        let reply = session
            .client
            .call(
                "session/prompt",
                json!({"sessionId": session.id, "prompt": blocks}),
            )
            .await?;
        assert_eq!(error_code(&reply), Some(-32602), "{uri:?}: {reply}");
        let message = reply["error"]["message"].as_str().unwrap_or_default();
        assert!(message.contains("is not text"), "{uri:?}: {reply}");
        assert!(message.contains("rename the file"), "{uri:?}: {reply}");
    }
    Ok(())
}

/// The driver would remove such a character, and then the line would name another file.
async fn assert_links_with_control_characters_are_refused(session: &WireSession) -> TestResult {
    for uri in ["file:///tmp/a%0Ab.txt", "file:///tmp/a%1Bb.txt", "a\tb"] {
        let blocks = json!([{"type": "resource_link", "uri": uri, "name": "a"}]);
        let reply = session
            .client
            .call(
                "session/prompt",
                json!({"sessionId": session.id, "prompt": blocks}),
            )
            .await?;
        assert_eq!(error_code(&reply), Some(-32602), "{uri:?}: {reply}");
        let message = reply["error"]["message"].as_str().unwrap_or_default();
        assert!(message.contains("control character"), "{uri:?}: {reply}");
    }
    Ok(())
}

/// A mark of writing direction is taken out before the paste, so the line would name another file.
async fn assert_links_with_direction_marks_are_refused(session: &WireSession) -> TestResult {
    for uri in ["file:///tmp/a%E2%80%8Eb.md", "file:///tmp/a%E2%80%AEb.md"] {
        let blocks = json!([{"type": "resource_link", "uri": uri, "name": "a"}]);
        let reply = session
            .client
            .call(
                "session/prompt",
                json!({"sessionId": session.id, "prompt": blocks}),
            )
            .await?;
        assert_eq!(error_code(&reply), Some(-32602), "{uri:?}: {reply}");
        let message = reply["error"]["message"].as_str().unwrap_or_default();
        assert!(
            message.contains("mark of writing direction"),
            "{uri:?}: {reply}"
        );
    }
    Ok(())
}

/// A link with an empty path names no file, and its line would vanish from the prompt.
async fn assert_links_without_a_path_are_refused(session: &WireSession) -> TestResult {
    for uri in ["file:", "file://localhost"] {
        let blocks = json!([{"type": "resource_link", "uri": uri, "name": "a"}]);
        let reply = session
            .client
            .call(
                "session/prompt",
                json!({"sessionId": session.id, "prompt": blocks}),
            )
            .await?;
        assert_eq!(error_code(&reply), Some(-32602), "{uri:?}: {reply}");
        let message = reply["error"]["message"].as_str().unwrap_or_default();
        assert!(message.contains("has no path"), "{uri:?}: {reply}");
    }
    Ok(())
}

async fn assert_links_on_another_computer_are_refused(session: &WireSession) -> TestResult {
    for (uri, host) in [
        ("file://otherhost/tmp/a.md", "otherhost"),
        ("file://192.168.1.20/tmp/a.md", "192.168.1.20"),
    ] {
        let blocks = json!([{"type": "resource_link", "uri": uri, "name": "a"}]);
        let reply = session
            .client
            .call(
                "session/prompt",
                json!({"sessionId": session.id, "prompt": blocks}),
            )
            .await?;
        assert_eq!(error_code(&reply), Some(-32602), "{uri}: {reply}");
        let message = reply["error"]["message"].as_str().unwrap_or_default();
        assert!(message.contains("another computer"), "{uri}: {reply}");
        assert!(message.contains(host), "{uri}: {reply}");
    }
    Ok(())
}

async fn assert_unknown_session_is_reported(client: &WireClient) -> TestResult {
    let reply = client
        .call("session/prompt", text_prompt("no-such-session", "hi"))
        .await?;
    assert_eq!(error_code(&reply), Some(-32002));
    assert_eq!(error_session_id(&reply), Some("no-such-session"));
    assert!(reply.pointer("/error/data/_meta").is_none());
    Ok(())
}

async fn assert_malformed_params_are_rejected(session: &WireSession) -> TestResult {
    for params in [
        json!({"sessionId": session.id}),
        json!({"prompt": [{"type": "text", "text": "hi"}]}),
        json!({"sessionId": session.id, "prompt": "not an array"}),
        json!({"sessionId": session.id, "prompt": [{"type": "bogus-block"}]}),
    ] {
        let reply = session.client.call("session/prompt", params).await?;
        assert_eq!(error_code(&reply), Some(-32602), "{reply}");
    }
    Ok(())
}

#[tokio::test]
async fn prompt_passes_text_and_resource_link_blocks_and_rejects_unsupported() -> TestResult {
    let captured = CapturedPrompts::default();
    let session = WireSession::start(capturing_driver(&captured)).await?;

    let blocks = json!([
        {"type": "text", "text": "read this"},
        {"type": "resource_link", "uri": "file:///tmp/notes.md", "name": "notes.md"},
        {"type": "text", "text": "thanks"}
    ]);
    let reply = session
        .client
        .call(
            "session/prompt",
            json!({"sessionId": session.id, "prompt": blocks}),
        )
        .await?;
    assert_eq!(reply["result"], json!({"stopReason": "end_turn"}));
    assert_captured_prompt(&captured);

    assert_unsupported_blocks_are_rejected(&session).await?;
    assert_refused_prompts_are_rejected_with_the_reason(&session).await?;
    assert_links_with_control_characters_are_refused(&session).await?;
    assert_links_with_unreadable_paths_are_refused(&session).await?;
    assert_links_with_direction_marks_are_refused(&session).await?;
    assert_links_without_a_path_are_refused(&session).await?;
    assert_links_on_another_computer_are_refused(&session).await?;
    assert_eq!(
        lock(&captured).len(),
        1,
        "rejected and refused prompts never reach driver"
    );
    assert_unknown_session_is_reported(&session.client).await?;
    assert_malformed_params_are_rejected(&session).await?;

    session.client.shutdown_and_join().await??;
    Ok(())
}
