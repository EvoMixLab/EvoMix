//! Pairing a `PermissionRequest` with the `PreToolUse` call it is about.

use std::collections::HashMap;

use serde_json::json;

use crate::claude_pty::pairing::{PairingKey, canonical};

#[test]
fn the_keys_of_every_object_are_in_order() {
    let input = json!({"b": 1, "a": {"d": [{"z": 1, "y": 2}], "c": true}});

    assert_eq!(
        canonical(&input).to_string(),
        r#"{"a":{"c":true,"d":[{"y":2,"z":1}]},"b":1}"#
    );
}

#[test]
fn values_that_are_not_objects_keep_their_order_and_value() {
    let input = json!([3, {"b": [2, 1], "a": "é"}, null, 1.5]);

    assert_eq!(
        canonical(&input).to_string(),
        r#"[3,{"a":"é","b":[2,1]},null,1.5]"#
    );
}

#[test]
fn the_same_tool_and_input_pair_the_same_way() {
    let first = PairingKey::new("Bash", &json!({"description": "List", "command": "ls"}));
    let second = PairingKey::new("Bash", &json!({"command": "ls", "description": "List"}));

    assert_eq!(first, second);
    assert_ne!(
        first,
        PairingKey::new("Read", &json!({"command": "ls", "description": "List"}))
    );
    assert_ne!(
        first,
        PairingKey::new("Bash", &json!({"command": "ls -la", "description": "List"}))
    );
}

#[test]
fn a_pairing_key_is_found_in_a_table() {
    let mut waiting = HashMap::new();
    let key = PairingKey::new("Write", &json!({"file_path": "/work/a", "content": "x"}));
    waiting.insert(key, "toolu_1");

    let lookup = PairingKey::new("Write", &json!({"content": "x", "file_path": "/work/a"}));
    assert_eq!(waiting.get(&lookup), Some(&"toolu_1"));
}
