//! The text of a message before it reaches Claude Code's terminal: cleaned, and what is refused.

use crate::TestResult;
use crate::claude_session::open;
use crate::wire_frames::error_code;

#[tokio::test]
async fn a_slash_command_is_refused() -> TestResult {
    let session = open().await?;
    for command in [
        "/status",
        " /status",
        "\u{a0}/status",
        "/status now",
        "/clear\nmore",
    ] {
        let reply = session.prompt(command).await?;
        assert_eq!(error_code(&reply), Some(-32602), "{command}: {reply}");
    }
    assert!(
        session.fake.events("prompt").is_empty(),
        "a command never reaches the terminal"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_lone_slash_is_refused() -> TestResult {
    let session = open().await?;
    for command in ["/", " /", "/ ", "\t/"] {
        let reply = session.prompt(command).await?;
        assert_eq!(error_code(&reply), Some(-32602), "{command}: {reply}");
    }
    assert!(
        session.fake.events("prompt").is_empty(),
        "a slash never reaches the terminal"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_path_that_starts_with_a_slash_is_a_plain_message() -> TestResult {
    let session = open().await?;

    let reply = session.prompt("/usr/bin/env").await?;

    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    assert_eq!(session.fake.events("prompt")[0]["text"], "/usr/bin/env");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_shell_command_is_refused_only_as_the_first_character() -> TestResult {
    let session = open().await?;
    for command in ["!ls", "!"] {
        let reply = session.prompt(command).await?;
        assert_eq!(error_code(&reply), Some(-32602), "{command}: {reply}");
    }
    assert!(
        session.fake.events("prompt").is_empty(),
        "a shell command never reaches the terminal"
    );
    // Behind a space, a tab, a line break, U+00A0 or U+3000 Claude Code takes it as plain text.
    let texts = ["  !echo hi", "\t!ls", "\n!ls", "\u{a0}!ls", "\u{3000}!ls"];
    for text in texts {
        let reply = session.prompt(text).await?;
        assert_eq!(
            reply["result"]["stopReason"], "end_turn",
            "{text:?}: {reply}"
        );
    }
    let events = session.fake.events("prompt");
    let reached: Vec<&str> = events
        .iter()
        .filter_map(|event| event["text"].as_str())
        .collect();
    assert_eq!(reached, texts);
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn control_characters_and_direction_marks_are_taken_out_before_the_paste() -> TestResult {
    let session = open().await?;

    let reply = session.prompt("a\u{202E}b\x00c\r\nd\te\u{200F}f").await?;

    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    let prompts = session.fake.events("prompt");
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0]["text"], "abc\nd\tef");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn zero_width_spaces_and_the_bom_stay_in_the_text() -> TestResult {
    let session = open().await?;

    let reply = session.prompt("a\u{200B}b\u{FEFF}c").await?;

    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    assert_eq!(
        session.fake.events("prompt")[0]["text"],
        "a\u{200B}b\u{FEFF}c"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_paste_marker_in_the_text_cannot_end_the_paste_early() -> TestResult {
    let session = open().await?;

    let reply = session.prompt("hello\x1b[201~world").await?;

    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    let prompts = session.fake.events("prompt");
    assert_eq!(prompts.len(), 1, "the paste stayed one message");
    assert_eq!(prompts[0]["text"], "hello[201~world");
    assert_eq!(prompts[0]["send"], "ctrl-x-cr");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_message_with_nothing_left_after_cleaning_is_refused() -> TestResult {
    let session = open().await?;

    let reply = session.prompt("\u{200B}\u{FEFF}\x00").await?;

    assert_eq!(error_code(&reply), Some(-32602), "{reply}");
    assert!(session.fake.events("prompt").is_empty());
    session.client.shutdown_and_join().await??;
    Ok(())
}
