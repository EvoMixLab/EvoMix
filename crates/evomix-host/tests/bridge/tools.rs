//! The tools that Claude Code runs and reports: their input, their output, and the files that they change.

use std::path::PathBuf;

use evomix_host::Event;
use serde_json::{Value, json};

use crate::TestResult;
use crate::talk::{finished, ready, started, text_content, tool_call, tool_update};

#[test]
fn a_tool_is_named_by_its_name_or_else_by_its_title_and_has_its_input_as_text() -> TestResult {
    let mut talk = ready()?;
    let untitled = json!({"sessionUpdate": "tool_call", "toolCallId": "t1",
        "title": "Read a file", "status": "pending"});
    talk.update(untitled);
    talk.update(tool_call("t2", "Read", json!({"file_path": "/work/a"})));
    let events = [
        started("t1", "Read a file", ""),
        started("t2", "Read", r#"{"file_path":"/work/a"}"#),
    ];
    assert_eq!(talk.take_events(), events);
    Ok(())
}

#[test]
fn a_completed_call_finishes_with_the_text_of_its_content() -> TestResult {
    let mut talk = ready()?;
    talk.update(tool_call("t1", "Bash", json!({"command": "ls"})));
    talk.take_events();
    let content = json!([text_content("a.txt"), text_content("b.txt")]);
    talk.update(tool_update("t1", "completed", content, Value::Null));
    assert_eq!(talk.take_events(), [finished("t1", "a.txt\nb.txt", false)]);
    Ok(())
}

#[test]
fn without_text_the_output_is_the_raw_output_as_it_is_or_as_json() -> TestResult {
    let outputs = [
        (json!("plain"), "plain"),
        (json!({"exit": 0}), r#"{"exit":0}"#),
        (Value::Null, ""),
    ];
    for (raw, expected) in outputs {
        let mut talk = ready()?;
        talk.update(tool_call("t1", "Bash", Value::Null));
        talk.take_events();
        talk.update(tool_update("t1", "failed", json!([]), raw));
        assert_eq!(talk.take_events(), [finished("t1", expected, true)]);
    }
    Ok(())
}

#[test]
fn only_the_first_end_of_a_call_counts_and_updates_that_are_not_ends_are_left_out() -> TestResult {
    let mut talk = ready()?;
    talk.update(tool_call("t1", "Bash", Value::Null));
    talk.take_events();
    talk.update(tool_update("t1", "pending", json!([]), Value::Null));
    talk.update(tool_update("t1", "in_progress", json!([]), Value::Null));
    talk.update(tool_update("t9", "completed", json!([]), Value::Null));
    assert!(talk.take_events().is_empty());
    talk.update(tool_update("t1", "completed", json!([]), Value::Null));
    talk.update(tool_update("t1", "failed", json!([]), json!("late")));
    assert_eq!(talk.take_events(), [finished("t1", "", false)]);
    Ok(())
}

#[test]
fn a_completed_write_edit_or_notebook_edit_reports_its_file_after_its_output() -> TestResult {
    for (name, key) in [
        ("Write", "file_path"),
        ("Edit", "file_path"),
        ("NotebookEdit", "notebook_path"),
    ] {
        let mut talk = ready()?;
        talk.update(tool_call("t1", name, json!({key: "/work/a.txt"})));
        talk.take_events();
        talk.update(tool_update("t1", "completed", json!([]), Value::Null));
        let changed = Event::FileChanged {
            path: PathBuf::from("/work/a.txt"),
        };
        assert_eq!(
            talk.take_events(),
            [finished("t1", "", false), changed],
            "{name}"
        );
    }
    Ok(())
}

#[test]
fn a_failed_write_or_another_tool_reports_no_file() -> TestResult {
    let mut talk = ready()?;
    talk.update(tool_call("t1", "Write", json!({"file_path": "/work/a"})));
    talk.update(tool_call("t2", "Bash", json!({"file_path": "/work/b"})));
    talk.take_events();
    talk.update(tool_update("t1", "failed", json!([]), Value::Null));
    talk.update(tool_update("t2", "completed", json!([]), Value::Null));
    assert_eq!(
        talk.take_events(),
        [finished("t1", "", true), finished("t2", "", false)]
    );
    Ok(())
}
