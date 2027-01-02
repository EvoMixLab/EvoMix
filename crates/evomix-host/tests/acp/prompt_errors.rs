//! How errors of the driver reach the client.

use evomix_host::acp::{DriverError, DriverErrorKind, TurnOutcome};
use serde_json::{Value, json};

use crate::TestResult;
use crate::mock_driver::MockDriver;
use crate::wire_frames::error_code;
use crate::wire_session::WireSession;

/// Code, kind and detail of the errors that the client receives; `None` stands for any text.
const WANTED_ERRORS: [(i64, Option<&str>, Option<&str>); 6] = [
    (
        -31001,
        Some("rate_limit"),
        Some("API Error: Rate limit reached"),
    ),
    (
        -32000,
        Some("authentication_failed"),
        Some("Run claude and sign in first"),
    ),
    (
        -31000,
        Some("oauth_org_not_allowed"),
        Some("org not allowed"),
    ),
    (-31000, Some("server_error"), Some("API Error: overloaded")),
    (-31000, None, Some("backend exploded")),
    (-31000, Some("billing_error"), None),
];

/// The errors behind `WANTED_ERRORS`, in the same order.
fn driver_errors() -> [DriverError; 6] {
    [
        DriverError::rate_limit("API Error: Rate limit reached"),
        DriverError::auth_required("Run claude and sign in first"),
        DriverError::model_error("oauth_org_not_allowed", "org not allowed"),
        DriverError::model_error("server_error", "API Error: overloaded"),
        DriverError::general("backend exploded"),
        DriverError::new(
            DriverErrorKind::General,
            "empty detail message",
            String::new(),
            Some("billing_error".to_owned()),
        ),
    ]
}

fn assert_text_field(data: &Value, field: &str, want: Option<&str>) {
    if let Some(want) = want {
        assert_eq!(data[field], json!(want));
    } else {
        assert!(
            data[field].as_str().is_some_and(|text| !text.is_empty()),
            "{field} non-empty fallback: {data}"
        );
    }
}

fn assert_structured_error(frame: &Value, code: i64) -> &Value {
    assert!(
        frame.get("result").is_none(),
        "error case must not return result: {frame}"
    );
    let error = &frame["error"];
    assert_eq!(error["code"], json!(code), "{frame}");
    assert!(
        error["message"]
            .as_str()
            .is_some_and(|message| !message.is_empty())
    );
    assert!(
        error.get("_meta").is_none(),
        "JSON-RPC error object never carries _meta: {error}"
    );
    let data = &error["data"];
    assert!(
        data.is_object(),
        "error.data carries structured details: {error}"
    );
    assert!(data.get("_meta").is_none());
    if code != -32000 {
        assert!(!(-32768..=-32000).contains(&code) && !(-32899..=-32800).contains(&code));
    }
    data
}

#[tokio::test]
async fn driver_errors_map_to_custom_and_auth_codes_with_structured_data() -> TestResult {
    let errors = driver_errors();
    let driver = MockDriver::with_prompt(move |_ctx, index, _blocks| {
        let outcome = match errors.get(index) {
            Some(error) => Err(error.clone()),
            None => Ok(TurnOutcome::end_turn()),
        };
        Box::pin(async move { outcome })
    });
    let session = WireSession::start(driver).await?;

    for (code, kind, detail) in WANTED_ERRORS {
        let frame = session.prompt("go").await?;
        let data = assert_structured_error(&frame, code);
        assert_text_field(data, "kind", kind);
        assert_text_field(data, "detail", detail);
        if code == -32000 {
            let message = frame["error"]["message"].as_str().unwrap_or_default();
            assert!(
                message.contains("sign in") && message.contains("claude"),
                "auth error tells the user what to do: {frame}"
            );
        }
    }

    let after_errors = session.prompt("again").await?;
    assert_eq!(after_errors["result"]["stopReason"], json!("end_turn"));
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn driver_error_messages_never_leak_hook_token_on_wire() -> TestResult {
    let token = "cafebabe0123456789abcdef01234567";
    let url_with_token = format!("http://127.0.0.1:45678/hook/{token}/PermissionRequest");
    let driver = MockDriver::with_prompt(move |_ctx, _index, _blocks| {
        let error = DriverError::new(
            DriverErrorKind::General,
            format!("Hook request failed at {url_with_token}"),
            format!("detail body from {url_with_token} failed"),
            Some("hook_error".to_owned()),
        );
        Box::pin(async move { Err(error) })
    });
    let session = WireSession::start(driver).await?;
    let frame = session.prompt("go").await?;
    assert_eq!(error_code(&frame), Some(-31000));
    let serialized = frame.to_string();
    assert!(
        !serialized.contains(token),
        "hook token leaked in JSON-RPC error: {serialized}"
    );
    assert!(
        !serialized.contains("/hook/"),
        "hook URL path leaked in JSON-RPC error: {serialized}"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn driver_refusal_with_invalid_params_is_32602_and_keeps_the_session() -> TestResult {
    let driver = MockDriver::with_prompt(move |_ctx, index, _blocks| {
        let outcome = if index == 0 {
            Err(DriverError::invalid_params(
                "compacting is not supported here",
            ))
        } else {
            Ok(TurnOutcome::end_turn())
        };
        Box::pin(async move { outcome })
    });
    let session = WireSession::start(driver).await?;

    // A slash command is refused by the host before the driver sees it, so the driver refusal needs plain text.
    let refused = session.prompt("compact the notes").await?;
    assert_eq!(error_code(&refused), Some(-32602), "{refused}");
    assert!(
        refused["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("compacting is not supported here")),
        "the refusal reason reaches the client: {refused}"
    );

    let after = session.prompt("hello").await?;
    assert_eq!(after["result"]["stopReason"], json!("end_turn"));
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_driver_that_panics_during_a_prompt_answers_and_the_session_goes_on() -> TestResult {
    let driver = MockDriver::with_prompt(|_ctx, index, _blocks| {
        Box::pin(async move {
            if index == 0 {
                panic!("the driver panicked in its prompt");
            }
            Ok(TurnOutcome::end_turn())
        })
    });
    let session = WireSession::start(driver).await?;
    let failed = session.prompt("first").await?;
    assert_eq!(error_code(&failed), Some(-31000), "{failed}");
    let message = failed["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("panicked"), "{failed}");
    let next = session.prompt("second").await?;
    assert_eq!(next["result"]["stopReason"], json!("end_turn"), "{next}");
    session.client.shutdown_and_join().await??;
    Ok(())
}
