//! Bookkeeping over a long session: finished calls leave the tables when their turn ends.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use agent_client_protocol::v1::schema::{SessionId, SessionUpdate, ToolCallStatus};
use serde_json::{Value, json};
use tokio::sync::{Notify, mpsc, watch};

use super::waits::SUBAGENT_WAIT_CAPACITY;
use super::{ToolHandle, lock_states};
use crate::acp::driver::{BoxFuture, DriverError};
use crate::acp::hook_types::PermissionRequestHook;
use crate::acp::late_orphans::LATE_ORPHAN_BYTE_BUDGET;
use crate::acp::outgoing::{Notice, UpdateSender, UpdateSink};
use crate::acp::pairing::PoolCounts;
use crate::acp::retired::RETIRED_IDS_CAP;

const TURNS: usize = 100;
const CALLS_PER_TURN: usize = 100;
const CALLS: usize = TURNS * CALLS_PER_TURN;
const PADDING_BYTES: usize = 1024;

#[derive(Debug, Default, PartialEq, Eq)]
struct TrackerCounts {
    tools: usize,
    order: usize,
    aliases: usize,
}

fn tracker_counts(handle: &ToolHandle) -> TrackerCounts {
    let states = lock_states(&handle.inner);
    TrackerCounts {
        tools: states.tools.len(),
        order: states.order.len(),
        aliases: states.aliases.len(),
    }
}

/// Drains the updates in the background and counts the `tool_call` announcements.
fn spawn_announce_counter() -> (UpdateSender, Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
    let (sender, mut receiver) = mpsc::channel::<SessionUpdate>(64);
    let announced = Arc::new(AtomicUsize::new(0));
    let counter = announced.clone();
    let drain = tokio::spawn(async move {
        while let Some(update) = receiver.recv().await {
            if matches!(update, SessionUpdate::ToolCall(_)) {
                counter.fetch_add(1, Ordering::SeqCst);
            }
        }
    });
    (UpdateSender::from_channel(sender), announced, drain)
}

fn bash_request(input: &Value) -> PermissionRequestHook {
    PermissionRequestHook {
        session_id: "hook-session".to_owned(),
        tool_name: "Bash".to_owned(),
        tool_input: input.clone(),
        ..Default::default()
    }
}

fn assert_bounded_after_turn(handle: &ToolHandle, turn: usize) {
    assert_eq!(
        tracker_counts(handle),
        TrackerCounts::default(),
        "turn {turn}: finished calls leave the tool tables"
    );
    let pool: PoolCounts = handle.inner.pool.counts();
    assert_eq!(pool.known, 0, "turn {turn}: no pairing id stays live");
    assert_eq!(pool.queued, 0, "turn {turn}: no pre-tool id stays queued");
    assert_eq!(pool.orphans, 0, "turn {turn}: no orphan stays queued");
    assert_eq!(pool.aliases, 0, "turn {turn}: no pairing alias stays live");
    assert!(
        pool.retired <= RETIRED_IDS_CAP,
        "turn {turn}: retired ids are capped: {pool:?}"
    );
}

#[tokio::test]
async fn ten_thousand_calls_leave_only_bounded_bookkeeping()
-> Result<(), Box<dyn std::error::Error>> {
    let (updates, announced, drain) = spawn_announce_counter();
    let handle = ToolHandle::new(SessionId::new("session-bounded"), updates, Duration::ZERO);
    let input = json!({"command": "ls"});
    for turn in 0..TURNS {
        for call in 0..CALLS_PER_TURN {
            let tool_use_id = format!("toolu_{turn}_{call}");
            handle
                .record_pre_tool("hook-session", &tool_use_id, "Bash", &input)
                .await;
            handle.complete_tool(&tool_use_id, false, "ok", None).await;
        }
        handle.sweep_open("Turn ended").await;
        assert_bounded_after_turn(&handle, turn);
    }

    let last_call = format!("toolu_{}_{}", TURNS - 1, CALLS_PER_TURN - 1);
    handle
        .record_pre_tool("hook-session", &last_call, "Bash", &input)
        .await;
    assert_eq!(
        handle.inner.pool.counts().queued,
        0,
        "a late replay of a finished call is not queued for pairing"
    );
    assert_eq!(tracker_counts(&handle), TrackerCounts::default());

    drop(handle);
    drain.await?;
    assert_eq!(
        announced.load(Ordering::SeqCst),
        CALLS,
        "one announcement per call, and the late replay adds none"
    );
    Ok(())
}

#[tokio::test]
async fn a_tool_use_that_arrives_after_its_turn_binds_the_permission_call()
-> Result<(), Box<dyn std::error::Error>> {
    let (updates, announced, drain) = spawn_announce_counter();
    let handle = ToolHandle::new(SessionId::new("session-late"), updates, Duration::ZERO);
    let input = json!({"command": "ls"});
    let (permission_id, _update) = handle.prepare_permission(&bash_request(&input)).await?;
    handle.sweep_open("Turn ended").await;
    let bound = handle
        .bind_tool_use("toolu_late", "Bash", &input, None)
        .await;
    assert_eq!(
        &*bound.0, permission_id,
        "the late tool use names the permission's call"
    );
    drop(handle);
    drain.await?;
    assert_eq!(
        announced.load(Ordering::SeqCst),
        1,
        "the late tool use adds no second announcement"
    );
    Ok(())
}

#[tokio::test]
async fn ten_thousand_permission_first_calls_keep_a_bounded_late_window()
-> Result<(), Box<dyn std::error::Error>> {
    let (updates, announced, drain) = spawn_announce_counter();
    let handle = ToolHandle::new(SessionId::new("session-window"), updates, Duration::ZERO);
    let mut first: Option<Value> = None;
    let mut last: Option<(String, Value)> = None;
    for turn in 0..TURNS {
        for call in 0..CALLS_PER_TURN {
            let padding = "x".repeat(PADDING_BYTES);
            let input = json!({"command": format!("ls {turn} {call} {padding}")});
            let (permission_id, _update) = handle.prepare_permission(&bash_request(&input)).await?;
            if first.is_none() {
                first = Some(input.clone());
            }
            last = Some((permission_id, input));
        }
        handle.sweep_open("Turn ended").await;
    }

    let pool = handle.inner.pool.counts();
    assert_eq!(pool.orphans, 0, "no live orphan outlives its turn");
    assert_eq!(pool.known, 0, "no pairing id stays live");
    assert!(
        pool.retired <= RETIRED_IDS_CAP,
        "retired ids are capped: {pool:?}"
    );
    assert!(
        pool.late > 0 && pool.late < CALLS,
        "the late window keeps some unbound orphans, not all: {pool:?}"
    );
    assert!(
        pool.late_bytes <= LATE_ORPHAN_BYTE_BUDGET,
        "the late window stays within its byte budget: {pool:?}"
    );

    let (newest_id, newest_input) = last.ok_or("no call ran")?;
    let newest = handle
        .bind_tool_use("toolu_newest", "Bash", &newest_input, None)
        .await;
    assert_eq!(
        &*newest.0, newest_id,
        "the newest call's late tool use binds to its permission id"
    );

    let oldest_input = first.ok_or("no call ran")?;
    let oldest = handle
        .bind_tool_use("toolu_oldest", "Bash", &oldest_input, None)
        .await;
    assert_eq!(
        &*oldest.0, "toolu_oldest",
        "an orphan that left the window is announced again"
    );

    drop(handle);
    drain.await?;
    assert_eq!(
        announced.load(Ordering::SeqCst),
        CALLS + 1,
        "one announcement per permission, plus the evicted orphan"
    );
    Ok(())
}

#[tokio::test]
async fn a_released_session_keeps_no_call_or_pairing_id() -> Result<(), Box<dyn std::error::Error>>
{
    let (updates, _announced, drain) = spawn_announce_counter();
    let handle = ToolHandle::new(SessionId::new("session-released"), updates, Duration::ZERO);
    let input = json!({"command": "ls"});
    handle
        .record_pre_tool("hook-session", "toolu_open", "Bash", &input)
        .await;
    handle
        .record_pre_tool(
            "hook-session",
            "toolu_queued",
            "Bash",
            &json!({"command": "pwd"}),
        )
        .await;
    assert_ne!(
        tracker_counts(&handle),
        TrackerCounts::default(),
        "the calls are tracked before the release"
    );
    assert_eq!(handle.inner.pool.counts().queued, 2);

    handle.sweep_open("Not completed").await;
    handle.release();

    assert_eq!(tracker_counts(&handle), TrackerCounts::default());
    let pool = handle.inner.pool.counts();
    assert_eq!(
        (pool.known, pool.queued, pool.orphans, pool.aliases),
        (0, 0, 0, 0),
        "the pairing ids leave with the session: {pool:?}"
    );
    drop(handle);
    drain.await?;
    Ok(())
}

#[tokio::test]
async fn a_subagent_call_survives_the_turn_end_and_is_never_announced()
-> Result<(), Box<dyn std::error::Error>> {
    let (updates, announced, drain) = spawn_announce_counter();
    let handle = ToolHandle::new(SessionId::new("session-subagent"), updates, Duration::ZERO);
    let input = json!({"command": "ls"});
    handle.record_subagent_pre_tool("agent-1", "Bash", &input, "toolu_sub");
    assert_eq!(
        handle.sweep_open("Turn ended").await,
        0,
        "a subagent call is not one of the main conversation's open calls"
    );
    assert_eq!(
        handle.pair_subagent_call("agent-1", "Bash", &input).await,
        Some("toolu_sub".to_owned()),
        "the subagent call is still there after the turn end"
    );
    drop(handle);
    drain.await?;
    assert_eq!(
        announced.load(Ordering::SeqCst),
        0,
        "a subagent call is never announced"
    );
    Ok(())
}

/// The prompt id that a tracked call carries.
fn prompt_of(handle: &ToolHandle, tool_use_id: &str) -> Option<String> {
    lock_states(&handle.inner)
        .tools
        .get(tool_use_id)
        .and_then(|tool| tool.prompt_id.clone())
}

#[tokio::test]
async fn a_transcript_call_belongs_to_the_prompt_it_names() -> Result<(), Box<dyn std::error::Error>>
{
    let (updates, _announced, drain) = spawn_announce_counter();
    let handle = ToolHandle::new(SessionId::new("session-owner"), updates, Duration::ZERO);
    let input = json!({"command": "ls"});
    handle
        .bind_tool_use("toolu_owned", "Bash", &input, Some("prompt-a"))
        .await;
    assert_eq!(
        prompt_of(&handle, "toolu_owned").as_deref(),
        Some("prompt-a")
    );
    drop(handle);
    drain.await?;
    Ok(())
}

#[tokio::test]
async fn a_known_call_without_a_prompt_id_takes_the_one_it_is_bound_with()
-> Result<(), Box<dyn std::error::Error>> {
    let (updates, _announced, drain) = spawn_announce_counter();
    let handle = ToolHandle::new(SessionId::new("session-adopt"), updates, Duration::ZERO);
    let input = json!({"command": "ls"});
    handle
        .record_pre_tool("hook-session", "toolu_known", "Bash", &input)
        .await;
    assert_eq!(prompt_of(&handle, "toolu_known"), None);
    handle
        .bind_tool_use("toolu_known", "Bash", &input, Some("prompt-b"))
        .await;
    assert_eq!(
        prompt_of(&handle, "toolu_known").as_deref(),
        Some("prompt-b")
    );
    drop(handle);
    drain.await?;
    Ok(())
}

#[tokio::test]
async fn a_prompt_id_that_a_call_already_has_stays() -> Result<(), Box<dyn std::error::Error>> {
    let (updates, _announced, drain) = spawn_announce_counter();
    let handle = ToolHandle::new(SessionId::new("session-stays"), updates, Duration::ZERO);
    let input = json!({"command": "ls"});
    handle
        .bind_tool_use("toolu_kept", "Bash", &input, Some("prompt-a"))
        .await;
    handle
        .bind_tool_use("toolu_kept", "Bash", &input, Some("prompt-b"))
        .await;
    assert_eq!(
        prompt_of(&handle, "toolu_kept").as_deref(),
        Some("prompt-a")
    );
    drop(handle);
    drain.await?;
    Ok(())
}

#[tokio::test]
async fn a_late_tool_use_gives_its_permission_call_the_prompt_id()
-> Result<(), Box<dyn std::error::Error>> {
    let (updates, _announced, drain) = spawn_announce_counter();
    let handle = ToolHandle::new(
        SessionId::new("session-late-owner"),
        updates,
        Duration::ZERO,
    );
    let input = json!({"command": "ls"});
    let (permission_id, _update) = handle.prepare_permission(&bash_request(&input)).await?;
    assert_eq!(prompt_of(&handle, &permission_id), None);
    handle
        .bind_tool_use("toolu_late_owned", "Bash", &input, Some("prompt-c"))
        .await;
    assert_eq!(
        prompt_of(&handle, &permission_id).as_deref(),
        Some("prompt-c")
    );
    drop(handle);
    drain.await?;
    Ok(())
}

/// Holds the failed status of a call until the test opens the gate; a flush answers at once, as the real barrier does.
struct HeldFailure {
    gate: watch::Receiver<bool>,
    held: Arc<Notify>,
    written: Arc<std::sync::Mutex<Vec<SessionUpdate>>>,
}

impl UpdateSink for HeldFailure {
    fn send_update(&self, update: SessionUpdate) -> BoxFuture<'_, Result<(), DriverError>> {
        Box::pin(async move {
            if is_failed(&update) {
                self.held.notify_one();
                let mut gate = self.gate.clone();
                let _ = gate.wait_for(|open| *open).await;
            }
            self.written
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(update);
            Ok(())
        })
    }

    fn send_notice(&self, _notice: Notice) -> BoxFuture<'_, Result<(), DriverError>> {
        Box::pin(async { Err(DriverError::general("the tools send no notices")) })
    }

    fn flush_updates(&self) -> BoxFuture<'_, Result<(), DriverError>> {
        Box::pin(async { Ok(()) })
    }
}

fn is_failed(update: &SessionUpdate) -> bool {
    matches!(
        update,
        SessionUpdate::ToolCallUpdate(update) if update.fields.status == Some(ToolCallStatus::Failed)
    )
}

#[tokio::test]
async fn a_turn_end_waits_for_a_failed_status_that_is_still_being_queued() {
    let (open, gate) = watch::channel(false);
    let held = Arc::new(Notify::new());
    let written = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = HeldFailure {
        gate,
        held: held.clone(),
        written: written.clone(),
    };
    let tools = ToolHandle::new(
        SessionId::new("s-held"),
        UpdateSender::new(sink),
        Duration::ZERO,
    );
    tools
        .record_pre_tool("s-held", "toolu_held", "Bash", &json!({"command": "ls"}))
        .await;

    let failing = tokio::spawn({
        let tools = tools.clone();
        async move { tools.complete_tool("toolu_held", true, "boom", None).await }
    });
    // The failed status is set and waits in the sink, not yet queued.
    held.notified().await;
    let turn_end = tokio::spawn({
        let tools = tools.clone();
        let written = written.clone();
        async move {
            tools.sweep_open("Not completed").await;
            let _ = tools.flush().await;
            let written = written.lock().unwrap_or_else(PoisonError::into_inner);
            written.iter().any(is_failed)
        }
    });
    // A turn end that does not wait finishes in these turns, while the failed status is still held.
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    open.send_replace(true);
    let saw_failure = turn_end.await.unwrap_or(false);
    let _ = failing.await;
    assert!(
        saw_failure,
        "the turn end passed the failed status before it was queued"
    );
}

#[tokio::test]
async fn a_subagent_wait_ends_with_its_call_and_the_list_is_bounded()
-> Result<(), Box<dyn std::error::Error>> {
    let (updates, _announced, drain) = spawn_announce_counter();
    let handle = ToolHandle::new(SessionId::new("session-waits"), updates, Duration::ZERO);
    let mut first = handle
        .watch_subagent_call_end("agent-1", "toolu_first")
        .ok_or("the first wait has no room")?;
    handle.end_subagent_call("agent-1", "toolu_first");
    assert!(
        tokio::time::timeout(Duration::from_secs(1), &mut first)
            .await
            .is_ok(),
        "the call's end ends its wait"
    );
    assert!(lock_states(&handle.inner).subagent_waits.is_empty());

    for number in 0..SUBAGENT_WAIT_CAPACITY {
        drop(handle.watch_subagent_call_end("agent-1", &format!("toolu_{number}")));
    }
    let beyond = handle.watch_subagent_call_end("agent-1", "toolu_beyond");
    assert!(beyond.is_none(), "a wait past the capacity is not kept");
    assert_eq!(
        lock_states(&handle.inner).subagent_waits.len(),
        SUBAGENT_WAIT_CAPACITY
    );
    drop(handle);
    drain.await?;
    Ok(())
}
