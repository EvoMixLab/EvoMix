//! The file before and after a change, which a request has if Claude Code wants to write or edit one.

use std::fs;
use std::os::unix::fs::symlink;

use serde_json::{Value, json};

use crate::TestResult;
use crate::receiver_setup::{LONG_EXPIRY, ReceiverSetup};

/// The `content` of the tool call, and why it has no difference.
async fn change_of(setup: &ReceiverSetup, tool: &str, input: &Value) -> TestResult<[Value; 2]> {
    let hook = setup.post_permission(tool, input.clone(), json!([]));
    let received = setup.mock.next_permission().await?;
    setup.select_option(&received, "reject-once");
    hook.reply().await?;
    let request = json!(received.request);
    let content = request["toolCall"]["content"].clone();
    Ok([content, request["_meta"]["evomix/noDiff"].clone()])
}

#[tokio::test]
async fn a_change_has_the_whole_file_before_and_after() -> TestResult {
    let folder = tempfile::tempdir()?;
    let [old, new, link] = ["old.txt", "new.txt", "link.txt"].map(|name| folder.path().join(name));
    fs::write(&old, "one\ntwo\ntwo\n")?;
    symlink("old.txt", &link)?;
    let setup = ReceiverSetup::start("acp-live", LONG_EXPIRY).await?;
    let cases = [
        (
            "Write",
            json!({"file_path": new, "content": "one"}),
            json!({"type": "diff", "path": new, "newText": "one"}),
        ),
        (
            "Write",
            json!({"file_path": old, "content": "one\n"}),
            json!({"type": "diff", "path": old, "oldText": "one\ntwo\ntwo\n", "newText": "one\n"}),
        ),
        (
            "Edit",
            json!({"file_path": new, "old_string": "", "new_string": "one\n"}),
            json!({"type": "diff", "path": new, "newText": "one\n"}),
        ),
        (
            "Edit",
            json!({"file_path": link, "old_string": "one", "new_string": "three"}),
            json!({"type": "diff", "path": link, "oldText": "one\ntwo\ntwo\n",
                "newText": "three\ntwo\ntwo\n"}),
        ),
        // With nothing in their place, the line breaks go too.
        (
            "Edit",
            json!({"file_path": old, "old_string": "two", "new_string": "", "replace_all": true}),
            json!({"type": "diff", "path": old, "oldText": "one\ntwo\ntwo\n", "newText": "one\n"}),
        ),
    ];
    for (tool, input, diff) in cases {
        let found = change_of(&setup, tool, &input).await?;
        assert_eq!(found, [json!([diff]), Value::Null], "{tool} {input}");
    }
    assert_eq!(fs::read_to_string(&old)?, "one\ntwo\ntwo\n");
    assert!(!new.exists(), "nobody has decided yet");
    setup.receiver.close();
    Ok(())
}

#[tokio::test]
async fn a_change_that_nobody_can_work_out_says_why() -> TestResult {
    let folder = tempfile::tempdir()?;
    let place = |name: &str| folder.path().join(name);
    fs::write(place("plain.txt"), "a\na\n")?;
    fs::write(place("mixed.txt"), "a\r\nb\n")?;
    fs::write(place("image.png"), [0x89, b'P', b'N', b'G', 0])?;
    let setup = ReceiverSetup::start("acp-live", LONG_EXPIRY).await?;
    let edit = |name: &str, old: &str| {
        let input = json!({"file_path": place(name), "old_string": old, "new_string": "x"});
        ("Edit", input)
    };
    let cases = [
        (edit("plain.txt", "b"), json!("not_found")),
        (edit("plain.txt", "a"), json!("unclear")),
        (edit("mixed.txt", "a"), json!("unclear")),
        (edit("image.png", "P"), json!("not_text")),
        (edit("", "a"), json!("not_readable")),
        (
            (
                "Write",
                json!({"file_path": place("image.png"), "content": "a"}),
            ),
            json!("not_text"),
        ),
        (("Write", json!({"file_path": "a"})), json!("unclear")),
        // Nobody has looked for a file.
        (("Bash", json!({"command": "ls"})), Value::Null),
        (
            (
                "NotebookEdit",
                json!({"notebook_path": place("a.ipynb"), "new_source": "a"}),
            ),
            Value::Null,
        ),
    ];
    for ((tool, input), reason) in cases {
        let found = change_of(&setup, tool, &input).await?;
        assert_eq!(found, [Value::Null, reason], "{tool} {input}");
    }
    setup.receiver.close();
    Ok(())
}
