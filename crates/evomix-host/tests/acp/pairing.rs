use std::time::Duration;

use evomix_host::acp::pairing::{PairingPool, canonical_json};
use serde_json::json;
use tokio::time::{Instant, sleep};

use crate::TestResult;

#[test]
fn canonical_json_sorts_object_keys_recursively_and_keeps_arrays() -> TestResult {
    let left = json!({"b": 1, "a": {"z": [3, {"y": 2, "x": 1}], "c": 2}});
    let right = json!({"a": {"c": 2, "z": [3, {"x": 1, "y": 2}]}, "b": 1});
    let canonical = canonical_json(&left);
    assert_eq!(canonical, r#"{"a":{"c":2,"z":[3,{"x":1,"y":2}]},"b":1}"#);
    assert_eq!(canonical, canonical_json(&right));
    assert_ne!(
        canonical_json(&json!([1, 2])),
        canonical_json(&json!([2, 1]))
    );
    Ok(())
}

#[tokio::test]
async fn pairing_uses_fifo_per_canonical_key_and_session_scope() -> TestResult {
    let pool = PairingPool::new();
    let input_a = json!({"command": "ls", "opts": {"b": 1, "a": 2}});
    let input_a_reordered = json!({"opts": {"a": 2, "b": 1}, "command": "ls"});

    assert!(pool.record_pre_tool("s1", "Bash", &input_a, "toolu_1"));
    assert!(pool.record_pre_tool("s1", "Bash", &input_a, "toolu_2"));
    assert!(
        !pool.record_pre_tool("s1", "Bash", &input_a, "toolu_1"),
        "duplicate tool_use_id ignored"
    );
    assert!(pool.record_pre_tool("s1", "Read", &input_a, "toolu_read"));
    assert!(pool.record_pre_tool("s2", "Bash", &input_a, "toolu_other_session"));

    let first = pool
        .pair_or_fallback("s1", "Bash", &input_a_reordered, Duration::from_millis(1))
        .await?;
    assert_eq!(first.tool_call_id, "toolu_1");
    assert!(first.paired_pre_tool);

    let second = pool
        .pair_or_fallback("s1", "Bash", &input_a, Duration::from_millis(1))
        .await?;
    assert_eq!(second.tool_call_id, "toolu_2");

    let other_session = pool
        .pair_or_fallback("s2", "Bash", &input_a, Duration::from_millis(1))
        .await?;
    assert_eq!(other_session.tool_call_id, "toolu_other_session");
    assert_eq!(pool.canonical_id("toolu_1"), "toolu_1");
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn fallback_waits_up_to_fifty_ms_for_late_pre_tool_use() -> TestResult {
    let pool = PairingPool::new();
    let input = json!({"command": "make test"});

    let late_pool = pool.clone();
    let late_input = input.clone();
    let task = tokio::spawn(async move {
        sleep(Duration::from_millis(10)).await;
        late_pool.record_pre_tool("s1", "Bash", &late_input, "toolu_late");
    });

    let start = Instant::now();
    let matched = pool
        .pair_or_fallback("s1", "Bash", &input, Duration::from_millis(50))
        .await?;
    assert_eq!(matched.tool_call_id, "toolu_late");
    assert!(matched.paired_pre_tool);
    assert!(start.elapsed() < Duration::from_millis(45));
    assert!(task.await.is_ok());

    // Nobody arrives: wait ends at 50 ms and falls back to a synthetic call_<hex> id.
    let start_miss = Instant::now();
    let fallback = pool
        .pair_or_fallback("s1", "Bash", &input, Duration::from_millis(50))
        .await?;
    assert!(fallback.tool_call_id.starts_with("call_"));
    assert!(fallback.tool_call_id.len() > 5);
    assert!(!fallback.paired_pre_tool);
    assert_eq!(start_miss.elapsed(), Duration::from_millis(50));
    Ok(())
}

#[test]
fn orphan_synthetic_ids_bind_once_in_fifo_to_real_ids() -> TestResult {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let pool = PairingPool::new();
    let input = json!({"command": "echo hi"});

    let first = rt.block_on(pool.pair_or_fallback("s1", "Bash", &input, Duration::ZERO))?;
    let second = rt.block_on(pool.pair_or_fallback("s1", "Bash", &input, Duration::ZERO))?;
    assert!(first.tool_call_id.starts_with("call_"));
    assert!(second.tool_call_id.starts_with("call_"));
    assert_ne!(first.tool_call_id, second.tool_call_id);

    let bound_first = pool.bind_orphan("Bash", &input, "toolu_real_1");
    assert_eq!(bound_first.as_deref(), Some(first.tool_call_id.as_str()));
    assert_eq!(pool.canonical_id("toolu_real_1"), first.tool_call_id);

    let bound_second = pool.bind_orphan("Bash", &input, "toolu_real_2");
    assert_eq!(bound_second.as_deref(), Some(second.tool_call_id.as_str()));

    assert_eq!(pool.bind_orphan("Bash", &input, "toolu_real_3"), None);
    assert_eq!(pool.canonical_id("toolu_unknown"), "toolu_unknown");
    Ok(())
}

/// A `PreToolUse` hook of the person can change the input after ours has seen it.
#[tokio::test(start_paused = true)]
async fn a_changed_input_takes_the_unfinished_call_of_the_same_tool_that_is_left() -> TestResult {
    let pool = PairingPool::new();
    let wait = Duration::from_millis(50);
    pool.record_pre_tool("s1", "Read", &json!({"file_path": "/a"}), "toolu_read");
    pool.record_pre_tool("s2", "Bash", &json!({"command": "ls"}), "toolu_elsewhere");
    for (command, id) in [
        ("ls", "toolu_done"),
        ("make", "toolu_1"),
        ("make test", "toolu_2"),
    ] {
        pool.record_pre_tool("s1", "Bash", &json!({"command": command}), id);
    }
    pool.mark_ended("toolu_done");

    // The exact input comes first, even when an older call of the tool is open.
    let exact = json!({"command": "make test"});
    let matched = pool.pair_or_fallback("s1", "Bash", &exact, wait).await?;
    assert_eq!(matched.tool_call_id, "toolu_2");

    // `ls` is also the input of a call that has finished, and that call is not the one that asks.
    let changed = json!({"command": "ls"});
    let matched = pool.pair_or_fallback("s1", "Bash", &changed, wait).await?;
    assert_eq!(matched.tool_call_id, "toolu_1");
    assert!(matched.paired_pre_tool);

    let other = json!({"command": "pwd"});
    let matched = pool.pair_or_fallback("s1", "Bash", &other, wait).await?;
    assert!(
        matched.tool_call_id.starts_with("call_"),
        "no call of this tool is open any more: {matched:?}"
    );
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_finished_call_takes_a_request_with_its_input_when_no_other_is_open() -> TestResult {
    let pool = PairingPool::new();
    let wait = Duration::from_millis(50);
    let list = json!({"command": "ls"});
    pool.record_pre_tool("s1", "Bash", &list, "toolu_done");
    pool.mark_ended("toolu_done");

    let matched = pool.pair_or_fallback("s1", "Bash", &list, wait).await?;
    assert_eq!(matched.tool_call_id, "toolu_done");

    let matched = pool.pair_or_fallback("s1", "Bash", &list, wait).await?;
    assert!(
        matched.tool_call_id.starts_with("call_"),
        "it answers one request only: {matched:?}"
    );
    Ok(())
}

/// Commands that only read run at the same time, and Claude Code asks about them in any order.
#[tokio::test(start_paused = true)]
async fn a_changed_input_finds_its_call_by_the_fields_that_stayed_the_same() -> TestResult {
    let pool = PairingPool::new();
    let wait = Duration::from_millis(50);
    for name in ["a", "b", "c"] {
        let input = json!({"command": format!("cat {name}"), "description": format!("Read {name}"), "timeout": 5});
        pool.record_pre_tool("s1", "Bash", &input, &format!("toolu_{name}"));
    }

    for name in ["b", "c", "a"] {
        let input = json!({"command": format!("wrapped cat {name}"), "description": format!("Read {name}"), "timeout": 5});
        let matched = pool.pair_or_fallback("s1", "Bash", &input, wait).await?;
        assert_eq!(matched.tool_call_id, format!("toolu_{name}"));
    }
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_changed_input_that_fits_two_calls_takes_neither() -> TestResult {
    let pool = PairingPool::new();
    let wait = Duration::from_millis(50);
    for (command, id) in [("make", "toolu_make"), ("ls", "toolu_1"), ("ls", "toolu_2")] {
        pool.record_pre_tool("s1", "Bash", &json!({"command": command}), id);
    }

    let changed = json!({"command": "wrapped ls"});
    let matched = pool.pair_or_fallback("s1", "Bash", &changed, wait).await?;
    assert!(matched.tool_call_id.starts_with("call_"), "{matched:?}");

    let exact = json!({"command": "make"});
    let matched = pool.pair_or_fallback("s1", "Bash", &exact, wait).await?;
    assert_eq!(
        matched.tool_call_id, "toolu_make",
        "its own request finds it"
    );

    // Two calls with the same input are as good as one, so the first of them is taken.
    let matched = pool.pair_or_fallback("s1", "Bash", &changed, wait).await?;
    assert_eq!(matched.tool_call_id, "toolu_1");
    Ok(())
}

#[test]
fn zero_wait_still_pairs_a_pre_tool_use_that_is_already_recorded() -> TestResult {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let pool = PairingPool::new();
    let input = json!({"command": "pwd"});
    assert!(pool.record_pre_tool("s1", "Bash", &input, "toolu_ready"));

    let matched = rt.block_on(pool.pair_or_fallback("s1", "Bash", &input, Duration::ZERO))?;
    assert_eq!(matched.tool_call_id, "toolu_ready");
    assert!(matched.paired_pre_tool);
    Ok(())
}
