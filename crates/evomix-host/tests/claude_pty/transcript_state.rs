//! What the transcript remembers from one line to the next: the lines it has seen and the
//! usage of each message.

use serde_json::json;

use crate::claude_pty::transcript::{Block, Record, Transcript, Usage};
use crate::common::{assistant, take, user};

#[test]
fn a_line_with_only_its_usage_keeps_the_count() {
    let mut transcript = Transcript::default();
    let line = assistant(
        "a1",
        json!([{"type": "thinking", "thinking": ""}]),
        json!({"input_tokens": 2, "output_tokens": 32000}),
    );

    assert_eq!(
        take(&mut transcript, &line),
        Some(Record::Assistant {
            uuid: "a1".to_owned(),
            message_id: "msg_1".to_owned(),
            blocks: Vec::new(),
            usage: Some(Usage {
                input_tokens: 2,
                cache_creation_input_tokens: 0,
                cache_read_input_tokens: 0,
                output_tokens: 32000,
            }),
        })
    );
}

#[test]
fn a_line_with_a_uuid_that_was_seen_is_used_once() {
    let mut transcript = Transcript::default();
    let line = user("u1", json!("Hello"));

    assert!(take(&mut transcript, &line).is_some());
    assert_eq!(take(&mut transcript, &line), None);
    assert!(take(&mut transcript, &user("u2", json!("Hello"))).is_some());
}

#[test]
fn the_lines_of_one_message_are_all_kept() {
    let mut transcript = Transcript::default();
    let mut thinking = assistant(
        "a1",
        json!([{"type": "thinking", "thinking": "Hmm."}]),
        json!({}),
    );
    let mut text = assistant("a2", json!([{"type": "text", "text": "Done."}]), json!({}));
    // Claude Code writes each block of a message as its own line; the lines share `message.id`.
    for line in [&mut thinking, &mut text] {
        line["message"]["id"] = json!("msg_shared");
    }

    let first = take(&mut transcript, &thinking);
    let second = take(&mut transcript, &text);

    assert_eq!(
        first,
        Some(Record::Assistant {
            uuid: "a1".to_owned(),
            message_id: "msg_shared".to_owned(),
            blocks: vec![Block::Thinking("Hmm.".to_owned())],
            usage: Some(Usage::default()),
        })
    );
    assert_eq!(
        second,
        Some(Record::Assistant {
            uuid: "a2".to_owned(),
            message_id: "msg_shared".to_owned(),
            blocks: vec![Block::Text("Done.".to_owned())],
            usage: Some(Usage::default()),
        })
    );
}

#[test]
fn a_repeated_tool_call_or_result_under_another_uuid_is_dropped() {
    let mut transcript = Transcript::default();
    let call =
        json!([{"type": "tool_use", "id": "toolu_1", "name": "Bash", "input": {"command": "ls"}}]);
    let first = assistant("a1", call.clone(), json!({}));
    let mixed = assistant(
        "a2",
        json!([{"type": "tool_use", "id": "toolu_1", "name": "Bash", "input": {"command": "ls"}},
        {"type": "text", "text": "Done."}]),
        json!({}),
    );
    let only = assistant("a3", call, json!({}));

    assert!(take(&mut transcript, &first).is_some());
    let Some(Record::Assistant { blocks, .. }) = take(&mut transcript, &mixed) else {
        panic!("mixed line lost");
    };
    assert_eq!(blocks, [Block::Text("Done.".to_owned())]);
    // The repeated call is left out, and the line stays for the usage it carries.
    let Some(Record::Assistant { blocks, usage, .. }) = take(&mut transcript, &only) else {
        panic!("the line with the repeated call lost its usage");
    };
    assert!(blocks.is_empty());
    assert_eq!(usage, Some(Usage::default()));

    let result = json!([{"tool_use_id": "toolu_1", "type": "tool_result", "content": "ok"}]);
    assert!(take(&mut transcript, &user("u1", result.clone())).is_some());
    assert_eq!(take(&mut transcript, &user("u2", result)), None);
    let two = json!([{"tool_use_id": "toolu_1", "type": "tool_result", "content": "ok"},
        {"tool_use_id": "toolu_2", "type": "tool_result", "content": "ok too"}]);
    let Some(Record::ToolResults { results, .. }) = take(&mut transcript, &user("u3", two)) else {
        panic!("results lost");
    };
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].tool_use_id, "toolu_2");
}

#[test]
fn an_assistant_line_with_a_uuid_that_was_seen_is_used_once() {
    let mut transcript = Transcript::default();
    let line = assistant("a1", json!([{"type": "text", "text": "Done."}]), json!({}));

    assert!(take(&mut transcript, &line).is_some());
    assert_eq!(take(&mut transcript, &line), None);
}

#[test]
fn the_lines_of_one_message_each_carry_the_usage_of_the_whole_message() {
    let mut transcript = Transcript::default();
    let mut lines = Vec::new();
    for (uuid, text, output) in [("a1", "One. ", 3), ("a2", "Two. ", 8), ("a3", "Three.", 12)] {
        let mut line = assistant(
            uuid,
            json!([{"type": "text", "text": text}]),
            json!({"input_tokens": 2, "output_tokens": output}),
        );
        line["message"]["id"] = json!("msg_shared");
        lines.push(line);
    }

    // Every line of a message repeats the usage so far: only the last one has the final count.
    let usages: Vec<Option<Usage>> = lines
        .iter()
        .map(|line| match take(&mut transcript, line) {
            Some(Record::Assistant { usage, .. }) => usage,
            other => panic!("not an assistant record: {other:?}"),
        })
        .collect();
    assert_eq!(
        usages
            .iter()
            .map(|usage| usage.map(|counts| counts.output_tokens))
            .collect::<Vec<_>>(),
        [Some(3), Some(8), Some(12)]
    );
}

#[test]
fn the_transcript_keeps_the_last_usage_of_each_message() {
    let mut transcript = Transcript::default();
    for (uuid, output) in [("a1", 3), ("a2", 8), ("a3", 12)] {
        let mut line = assistant(
            uuid,
            json!([{"type": "text", "text": "x"}]),
            json!({"input_tokens": 2, "output_tokens": output}),
        );
        line["message"]["id"] = json!("msg_shared");
        assert!(take(&mut transcript, &line).is_some());
    }
    let mut other = assistant(
        "a4",
        json!([{"type": "text", "text": "y"}]),
        json!({"input_tokens": 1, "output_tokens": 5}),
    );
    other["message"]["id"] = json!("msg_other");
    assert!(take(&mut transcript, &other).is_some());

    assert_eq!(
        transcript
            .usage_of("msg_shared")
            .map(|usage| usage.output_tokens),
        Some(12)
    );
    assert_eq!(
        transcript
            .usage_of("msg_other")
            .map(|usage| usage.output_tokens),
        Some(5)
    );
    assert_eq!(transcript.usage_of("msg_unknown"), None);
}
