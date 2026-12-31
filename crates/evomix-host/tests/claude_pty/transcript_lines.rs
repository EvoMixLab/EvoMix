//! Which lines of a transcript belong to the conversation, and which do not.

use serde_json::{Value, json};

use crate::claude_pty::transcript::{Block, Record, RowEnd, Transcript, Usage};
use crate::common::{assistant, take, user};

#[test]
fn a_line_of_a_side_agent_is_not_part_of_the_conversation() {
    let mut transcript = Transcript::default();
    let mut said = assistant(
        "a1",
        json!([{"type": "text", "text": "Sub-agent text."}]),
        json!({}),
    );
    said["isSidechain"] = json!(true);
    assert_eq!(take(&mut transcript, &said), None);

    let mut result = user(
        "u1",
        json!([{"tool_use_id": "toolu_1", "type": "tool_result", "content": "ok"}]),
    );
    result["isSidechain"] = json!(true);
    assert_eq!(take(&mut transcript, &result), None);

    let mut call = assistant(
        "a2",
        json!([{"type": "tool_use", "id": "toolu_2", "name": "Bash", "input": {}}]),
        json!({}),
    );
    call["isSidechain"] = json!(true);
    assert_eq!(take(&mut transcript, &call), None);

    let mut main = assistant(
        "a3",
        json!([{"type": "text", "text": "Main text."}]),
        json!({}),
    );
    main["isSidechain"] = json!(false);
    assert!(matches!(
        take(&mut transcript, &main),
        Some(Record::Assistant { .. })
    ));
}

#[test]
fn an_interrupt_marker_is_not_something_the_person_wrote() {
    let mut transcript = Transcript::default();
    // The line Claude Code 2.1.358 writes when a turn is interrupted; only some carry the id.
    let marker = json!({
        "type": "user",
        "uuid": "u-marker",
        "message": {"role": "user", "content": [{"type": "text", "text": "[Request interrupted by user]"}]},
        "rowSource": "harness",
        "interruptedMessageId": "msg_test",
        "isSidechain": false,
    });
    assert_eq!(
        take(&mut transcript, &marker),
        Some(Record::TurnEnd(RowEnd::Interrupt))
    );

    let mut harness = user("u1", json!([{"type": "text", "text": ""}]));
    harness["rowSource"] = json!("harness");
    assert_eq!(
        take(&mut transcript, &harness),
        Some(Record::TurnEnd(RowEnd::Interrupt))
    );

    let mut interrupted = user("u2", json!("[Request interrupted by user]"));
    interrupted["interruptedMessageId"] = json!("msg_1");
    assert_eq!(take(&mut transcript, &interrupted), None);

    // The feedback of a Stop hook has the same source but is meta, so it ends nothing.
    let mut feedback = user("u3", json!([{"type": "text", "text": "Keep going."}]));
    feedback["rowSource"] = json!("harness");
    feedback["isMeta"] = json!(true);
    assert_eq!(take(&mut transcript, &feedback), None);

    let mut meta = user("u4", json!("<command-name>/clear</command-name>"));
    meta["isMeta"] = json!(true);
    assert_eq!(take(&mut transcript, &meta), None);

    let mut summary = user(
        "u5",
        json!("This session is being continued from a previous conversation."),
    );
    summary["isCompactSummary"] = json!(true);
    assert_eq!(take(&mut transcript, &summary), None);
}

#[test]
fn a_turn_duration_row_ends_a_turn_claude_finished() {
    let mut transcript = Transcript::default();
    let duration = json!({
        "type": "system", "subtype": "turn_duration", "uuid": "s1",
        "isSidechain": false, "durationMs": 237, "isMeta": false,
    });
    assert_eq!(
        take(&mut transcript, &duration),
        Some(Record::TurnEnd(RowEnd::Stop))
    );
    // The same row twice is one end.
    assert_eq!(take(&mut transcript, &duration), None);

    for subtype in ["stop_hook_summary", "compact_boundary", "api_error"] {
        let other =
            json!({"type": "system", "subtype": subtype, "uuid": "s2", "isSidechain": false});
        assert_eq!(take(&mut transcript, &other), None, "{subtype}");
    }
    let mut side =
        json!({"type": "system", "subtype": "turn_duration", "uuid": "s3", "isSidechain": true});
    assert_eq!(take(&mut transcript, &side), None);
    side["isSidechain"] = json!(false);
    side["uuid"] = json!("s4");
    assert_eq!(
        take(&mut transcript, &side),
        Some(Record::TurnEnd(RowEnd::Stop))
    );
}

#[test]
fn only_a_human_origin_is_the_persons_word() {
    let mut transcript = Transcript::default();
    for kind in [
        "channel",
        "peer",
        "task-notification",
        "coordinator",
        "unclassified",
        "observer",
        "observer-activity",
        "auto-continuation",
    ] {
        let mut notice = user(kind, json!("Background task finished."));
        notice["origin"] = json!({"kind": kind});
        assert_eq!(
            take(&mut transcript, &notice),
            Some(Record::Prompt {
                uuid: kind.to_owned()
            }),
            "{kind}: a prompt Claude Code wrote itself"
        );
    }

    let mut reminder = user("u7", json!("A reminder."));
    reminder["origin"] = json!({"kind": "human"});
    reminder["isMeta"] = json!(true);
    assert_eq!(
        take(&mut transcript, &reminder),
        None,
        "a reminder with a human origin is no prompt"
    );

    let mut person = user("u6", json!("Carry on."));
    person["isSidechain"] = json!(false);
    person["rowSource"] = Value::Null;
    person["origin"] = json!({"kind": "human"});
    assert_eq!(
        take(&mut transcript, &person),
        Some(Record::User {
            uuid: "u6".to_owned(),
            text: "Carry on.".to_owned(),
        })
    );
}

#[test]
fn an_api_error_line_ends_the_turn_and_is_not_something_the_assistant_wrote() {
    let mut transcript = Transcript::default();
    let mut line = assistant(
        "a1",
        json!([{"type": "text", "text": "API Error: Rate limit reached"}]),
        json!({}),
    );
    // Claude Code writes the error under the synthetic model name.
    line["message"]["model"] = json!("<synthetic>");
    line["isApiErrorMessage"] = json!(true);

    assert_eq!(
        take(&mut transcript, &line),
        Some(Record::TurnEnd(RowEnd::Error))
    );
}

#[test]
fn a_synthetic_line_is_not_something_the_assistant_wrote() {
    let mut transcript = Transcript::default();
    let mut placeholder = assistant(
        "a1",
        json!([{"type": "text", "text": "No response requested."}]),
        json!({}),
    );
    placeholder["message"]["model"] = json!("<synthetic>");
    assert_eq!(take(&mut transcript, &placeholder), None);

    // The model wrote the same sentence itself; that line stays.
    let mut real = assistant(
        "a2",
        json!([{"type": "text", "text": "No response requested."}]),
        json!({}),
    );
    real["message"]["model"] = json!("claude-opus-4-5-20251101");
    assert!(matches!(
        take(&mut transcript, &real),
        Some(Record::Assistant { .. })
    ));
}

#[test]
fn an_empty_thinking_block_is_left_out() {
    let mut transcript = Transcript::default();
    let line = assistant(
        "a1",
        json!([
            {"type": "thinking", "thinking": "", "signature": "sig"},
            {"type": "text", "text": "Done."},
        ]),
        json!({}),
    );

    let Some(Record::Assistant { blocks, .. }) = take(&mut transcript, &line) else {
        panic!("not an assistant record");
    };
    assert_eq!(blocks, [Block::Text("Done.".to_owned())]);
}

#[test]
fn an_assistant_line_with_only_empty_thinking_is_left_out() {
    let mut transcript = Transcript::default();
    let line = assistant(
        "a1",
        json!([{"type": "thinking", "thinking": ""}]),
        Value::Null,
    );

    assert_eq!(take(&mut transcript, &line), None);
}

#[test]
fn a_number_written_as_null_in_usage_keeps_the_line() {
    let mut transcript = Transcript::default();
    let line = assistant(
        "a1",
        json!([{"type": "text", "text": "Done."}]),
        json!({"input_tokens": 2, "cache_creation_input_tokens": null,
            "cache_read_input_tokens": 100, "output_tokens": 5}),
    );

    let Some(Record::Assistant { blocks, .. }) = take(&mut transcript, &line) else {
        panic!("the line was lost");
    };
    assert_eq!(blocks, [Block::Text("Done.".to_owned())]);
    assert_eq!(
        transcript.usage_of("msg_1"),
        Some(Usage {
            input_tokens: 2,
            cache_creation_input_tokens: 0,
            cache_read_input_tokens: 100,
            output_tokens: 5,
        })
    );
}

#[test]
fn only_a_prompt_the_person_typed_becomes_user_text() {
    let mut transcript = Transcript::default();
    // 1. A prompt the person typed: the content is a string, without `isMeta` or `rowSource`.
    let prompt = user("u1", json!("Fix the failing test."));
    assert_eq!(
        take(&mut transcript, &prompt),
        Some(Record::User {
            uuid: "u1".to_owned(),
            text: "Fix the failing test.".to_owned(),
        })
    );
    // 2. A tool result: the content is an array of `tool_result` blocks.
    let result = user(
        "u2",
        json!([{"tool_use_id": "toolu_1", "type": "tool_result", "content": "ok"}]),
    );
    assert!(matches!(
        take(&mut transcript, &result),
        Some(Record::ToolResults { .. })
    ));

    // 3. The marks of an interrupted turn, in both wordings Claude Code 2.1.358 writes, end the
    // turn and are not user text.
    for (uuid, text) in [
        ("u3", "[Request interrupted by user]"),
        ("u4", "[Request interrupted by user for tool use]"),
    ] {
        let mut marker = user(uuid, json!([{"type": "text", "text": text}]));
        marker["rowSource"] = json!("harness");
        marker["interruptedMessageId"] = json!("msg_test");
        marker["isSidechain"] = json!(false);
        assert_eq!(
            take(&mut transcript, &marker),
            Some(Record::TurnEnd(RowEnd::Interrupt)),
            "{text}"
        );
    }
}

#[test]
fn a_reminder_an_echo_or_a_side_agent_is_not_user_text() {
    let mut transcript = Transcript::default();
    // A reminder that Claude Code injects, and the output of a local command such as `/status`.
    for text in [
        "<system-reminder>Keep the style.</system-reminder>",
        "<local-command-stdout>ok</local-command-stdout>",
    ] {
        let mut meta = user("u5", json!(text));
        meta["isMeta"] = json!(true);
        assert_eq!(take(&mut transcript, &meta), None);
    }

    // The echo of a shell command the person ran with `!`.
    let mut echo = user("u6", json!("!ls -la"));
    echo["rowSource"] = json!("local");
    assert_eq!(take(&mut transcript, &echo), None);

    // A line of a side agent.
    let mut side = user("u7", json!("Sub-agent text."));
    side["isSidechain"] = json!(true);
    assert_eq!(take(&mut transcript, &side), None);
}

#[test]
fn a_pasted_text_in_a_user_line_is_unwrapped() {
    let mut transcript = Transcript::default();
    let wrapped =
        "\n\n<pasted_content id=\"a1b2\">\nline one\nline two\n</pasted_content id=\"a1b2\">\n";
    assert_eq!(
        take(&mut transcript, &user("u1", json!(wrapped))),
        Some(Record::User {
            uuid: "u1".to_owned(),
            text: "line one\nline two".to_owned(),
        })
    );
    let blocks = json!([{"type": "text", "text": wrapped}]);
    assert_eq!(
        take(&mut transcript, &user("u2", blocks)),
        Some(Record::User {
            uuid: "u2".to_owned(),
            text: "line one\nline two".to_owned(),
        })
    );
}

#[test]
fn a_tool_result_with_a_row_source_is_still_a_result() {
    let mut transcript = Transcript::default();
    let mut line = user(
        "u1",
        json!([{"tool_use_id": "toolu_1", "type": "tool_result", "content": "ok"}]),
    );
    line["rowSource"] = json!("harness");

    assert!(matches!(
        take(&mut transcript, &line),
        Some(Record::ToolResults { .. })
    ));
}
