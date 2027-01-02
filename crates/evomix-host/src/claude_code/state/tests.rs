use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_client_protocol::v1::schema::{SessionId, StopReason};

use super::*;
use crate::acp::driver::{BoxFuture, DriverError};
use crate::acp::outgoing::{Notice, UpdateSender, UpdateSink};
use crate::acp::tools::ToolHandle;
use crate::acp::turn::TurnEndSignal;
use crate::claude_code::turn::TurnEnd;
use crate::claude_code::turn_end::{CancelPhase, EndKind};
use crate::claude_code::writer::Writer;
use crate::claude_pty::display::Batch;
use crate::pty::Pty;

/// A sink that refuses every update with the same error.
struct RefusingSink(DriverError);

impl UpdateSink for RefusingSink {
    fn send_update(&self, _update: SessionUpdate) -> BoxFuture<'_, Result<(), DriverError>> {
        let error = self.0.clone();
        Box::pin(async move { Err(error) })
    }

    fn send_notice(&self, _notice: Notice) -> BoxFuture<'_, Result<(), DriverError>> {
        let error = self.0.clone();
        Box::pin(async move { Err(error) })
    }

    fn flush_updates(&self) -> BoxFuture<'_, Result<(), DriverError>> {
        Box::pin(async { Ok(()) })
    }
}

struct Fixture {
    shared: Shared,
    _slave: std::os::fd::OwnedFd,
    _writer_task: tokio::task::JoinHandle<()>,
}

/// A sink that takes every update.
struct AcceptingSink;

impl UpdateSink for AcceptingSink {
    fn send_update(&self, _update: SessionUpdate) -> BoxFuture<'_, Result<(), DriverError>> {
        Box::pin(async { Ok(()) })
    }

    fn send_notice(&self, _notice: Notice) -> BoxFuture<'_, Result<(), DriverError>> {
        Box::pin(async { Ok(()) })
    }

    fn flush_updates(&self) -> BoxFuture<'_, Result<(), DriverError>> {
        Box::pin(async { Ok(()) })
    }
}

fn refusing(error: DriverError) -> std::io::Result<Fixture> {
    with_sink(RefusingSink(error))
}

fn accepting() -> std::io::Result<Fixture> {
    with_sink(AcceptingSink)
}

fn with_sink(sink: impl UpdateSink + 'static) -> std::io::Result<Fixture> {
    let updates = UpdateSender::new(sink);
    let (pty, slave) = Pty::open(50, 200)?;
    let (writer, writer_task) = Writer::start(Arc::new(pty));
    let tools = ToolHandle::new(
        SessionId::new("test"),
        updates.clone(),
        Duration::from_secs(1),
    );
    Ok(Fixture {
        shared: Shared::new(
            updates,
            tools,
            writer,
            std::path::PathBuf::from("/tmp/t.jsonl"),
        ),
        _slave: slave,
        _writer_task: writer_task,
    })
}

#[tokio::test]
async fn an_update_the_server_refuses_is_a_lost_event() -> std::io::Result<()> {
    let fixture = refusing(DriverError::general("update kind not allowed"))?;
    let Ok(mut turn) = fixture.shared.turns().begin() else {
        panic!("no turn runs yet");
    };

    fixture
        .shared
        .on_display(Batch {
            message_id: "d1".to_owned(),
            prompt_id: "p1".to_owned(),
            index: 0,
            last: true,
            delta: "text".to_owned(),
        })
        .await;

    let reason = fixture.shared.fault();
    assert!(reason.is_some(), "the lost update is a fault");
    let TurnEnd::Fault(ended) = turn.wait().await else {
        panic!("the turn must end with the fault");
    };
    assert_eq!(reason.as_ref(), Some(&ended));
    assert_eq!(ended.kind, "hook_fault");
    assert!(
        ended.message.contains("update kind not allowed"),
        "{}",
        ended.message
    );
    Ok(())
}

#[tokio::test]
async fn an_update_after_the_connection_closed_is_not_a_fault() -> std::io::Result<()> {
    let fixture = refusing(DriverError::cancelled("session update queue closed"))?;
    let Ok(mut turn) = fixture.shared.turns().begin() else {
        panic!("no turn runs yet");
    };

    fixture
        .shared
        .on_display(Batch {
            message_id: "d1".to_owned(),
            prompt_id: "p1".to_owned(),
            index: 0,
            last: true,
            delta: "text".to_owned(),
        })
        .await;

    assert!(fixture.shared.fault().is_none(), "nobody is left to tell");
    let waited = tokio::time::timeout(Duration::from_millis(50), turn.wait()).await;
    assert!(waited.is_err(), "the turn goes on");
    Ok(())
}

#[tokio::test]
async fn a_cancel_right_after_the_prompt_takes_its_slot_waits_for_the_turn() -> std::io::Result<()>
{
    let fixture = refusing(DriverError::general("update kind not allowed"))?;
    let Ok(guard) = fixture.shared.turns().begin() else {
        panic!("no turn runs yet");
    };
    assert_eq!(
        fixture.shared.cancel_phase().await,
        CancelPhase::Pending,
        "the turn has not begun yet, but the prompt holds its slot"
    );
    fixture.shared.begin_turn().await;
    assert_eq!(fixture.shared.cancel_phase().await, CancelPhase::Pending);
    fixture.shared.message_accepted().await;
    assert_eq!(fixture.shared.cancel_phase().await, CancelPhase::Live);
    drop(guard);
    Ok(())
}

#[tokio::test]
async fn a_prompt_dropped_before_it_begins_leaves_no_cancel_waiting() -> std::io::Result<()> {
    let fixture = refusing(DriverError::general("update kind not allowed"))?;
    let guard = fixture.shared.turns().begin().ok();
    drop(guard);
    assert_eq!(fixture.shared.cancel_phase().await, CancelPhase::Idle);
    Ok(())
}

#[tokio::test]
async fn a_cancel_for_the_next_prompt_after_a_stopped_turn_waits_for_it() -> std::io::Result<()> {
    let fixture = refusing(DriverError::general("update kind not allowed"))?;
    let stopped = fixture.shared.turns().begin().ok();
    fixture.shared.begin_turn().await;
    fixture.shared.message_accepted().await;
    fixture
        .shared
        .on_hook_end(
            None,
            TurnEndSignal::Interrupt {
                source: "user".to_owned(),
                reason: "stop".to_owned(),
                via: Some("terminal".to_owned()),
            },
        )
        .await;
    fixture.shared.finish_turn(false).await;
    drop(stopped);
    assert_eq!(
        fixture.shared.cancel_phase().await,
        CancelPhase::Over,
        "a cancel after the stopped turn still clears the draft"
    );

    let Ok(next) = fixture.shared.turns().begin() else {
        panic!("no turn runs yet");
    };
    assert_eq!(
        fixture.shared.cancel_phase().await,
        CancelPhase::Pending,
        "the next prompt holds its slot and its turn has not begun yet"
    );
    fixture.shared.begin_turn().await;
    fixture.shared.message_accepted().await;
    assert_eq!(fixture.shared.cancel_phase().await, CancelPhase::Live);
    drop(next);
    Ok(())
}

/// Collects the fields of every event a test's subscriber sees.
struct Capture(std::sync::Arc<std::sync::Mutex<Vec<String>>>);

impl tracing::Subscriber for Capture {
    fn enabled(&self, _metadata: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        let mut fields = Fields::default();
        event.record(&mut fields);
        let mut lines = self.0.lock().unwrap_or_else(|error| error.into_inner());
        lines.push(fields.text);
    }
    fn enter(&self, _span: &tracing::span::Id) {}
    fn exit(&self, _span: &tracing::span::Id) {}
}

#[derive(Default)]
struct Fields {
    text: String,
}

impl tracing::field::Visit for Fields {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if !self.text.is_empty() {
            self.text.push(' ');
        }
        self.text.push_str(&format!("{}={:?}", field.name(), value));
    }
}

#[test]
fn a_failed_mcp_server_is_reported_with_its_name_and_error() {
    let lines = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let _guard = tracing::subscriber::set_default(Capture(lines.clone()));

    super::text::report_failed_mcp_server(&crate::claude_pty::transcript::FailedMcpServer {
        name: "fs".to_owned(),
        error_code: Some("ENOENT".to_owned()),
        error: Some("spawn /nope ENOENT".to_owned()),
    });

    let lines = lines.lock().unwrap_or_else(|error| error.into_inner());
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("server=fs"), "{lines:?}");
    assert!(lines[0].contains("error_code=\"ENOENT\""), "{lines:?}");
    assert!(lines[0].contains("spawn /nope ENOENT"), "{lines:?}");
    assert!(
        lines[0].contains("an MCP server of the session did not connect"),
        "{lines:?}"
    );
}

#[tokio::test]
async fn an_end_of_other_work_ready_with_the_acceptance_is_settled_before_the_prompt_waits()
-> std::io::Result<()> {
    let fixture = accepting()?;
    let Ok(mut turn) = fixture.shared.turns().begin() else {
        panic!("no turn runs yet");
    };
    fixture.shared.begin_turn().await;
    fixture.shared.on_user_row(false).await;
    fixture
        .shared
        .on_hook_end(
            None,
            TurnEndSignal::Stop {
                last_assistant_message: None,
            },
        )
        .await;
    fixture.shared.on_turn_row(EndKind::Stop).await;
    assert!(
        fixture.shared.message_accepted().await,
        "the turn ended before the message was accepted"
    );
    let end = turn.wait().await;
    assert!(
        end.other_work().unwrap_or(false),
        "the end of other work was a normal stop"
    );
    fixture.shared.finish_other_work(&end).await;
    let waited = tokio::time::timeout(Duration::from_millis(50), turn.wait()).await;
    assert!(
        waited.is_err(),
        "the prompt waits for the end of its own turn"
    );
    Ok(())
}

#[tokio::test]
async fn a_fault_before_acceptance_is_not_the_end_of_other_work() -> std::io::Result<()> {
    let fixture = accepting()?;
    let Ok(mut turn) = fixture.shared.turns().begin() else {
        panic!("no turn runs yet");
    };
    fixture.shared.begin_turn().await;
    fixture.shared.on_user_row(false).await;
    fixture
        .shared
        .fail("hook_fault", "detail".to_owned(), "message".to_owned());
    fixture
        .shared
        .on_hook_end(
            None,
            TurnEndSignal::Stop {
                last_assistant_message: None,
            },
        )
        .await;
    fixture.shared.on_turn_row(EndKind::Stop).await;
    assert!(fixture.shared.message_accepted().await);
    let end = turn.wait().await;
    assert!(
        matches!(end, TurnEnd::Fault(_)) && end.other_work().is_none(),
        "a fault ends the prompt although a turn end was recorded"
    );
    Ok(())
}

/// A sink that records the own-work notices it gets.
struct NoticeSink(Arc<Mutex<Vec<&'static str>>>);

impl UpdateSink for NoticeSink {
    fn send_update(&self, _update: SessionUpdate) -> BoxFuture<'_, Result<(), DriverError>> {
        Box::pin(async { Ok(()) })
    }

    fn send_notice(&self, notice: Notice) -> BoxFuture<'_, Result<(), DriverError>> {
        let name = match notice {
            Notice::OwnWorkStarted => Some("started"),
            Notice::OwnWorkEnded { .. } => Some("ended"),
            _ => None,
        };
        let sink = self.0.clone();
        Box::pin(async move {
            if let Some(name) = name {
                lock(&sink).push(name);
            }
            Ok(())
        })
    }

    fn flush_updates(&self) -> BoxFuture<'_, Result<(), DriverError>> {
        Box::pin(async { Ok(()) })
    }
}

fn recording() -> std::io::Result<(Fixture, Arc<Mutex<Vec<&'static str>>>)> {
    let notices = Arc::new(Mutex::new(Vec::new()));
    let fixture = with_sink(NoticeSink(notices.clone()))?;
    Ok((fixture, notices))
}

#[tokio::test]
async fn own_work_that_began_after_a_prompt_turn_ended_is_not_ended_by_its_finish()
-> std::io::Result<()> {
    let (fixture, notices) = recording()?;
    let shared = &fixture.shared;
    shared
        .tell_own_work_started(Some("prompt-own".to_owned()))
        .await;
    shared
        .end_own_work_with_prompt(Some("prompt-1"), Ok(StopReason::EndTurn))
        .await;
    assert_eq!(
        *lock(&notices),
        ["started"],
        "the prompt's end does not end own work of another turn"
    );
    shared
        .end_own_work_with_prompt(Some("prompt-own"), Ok(StopReason::EndTurn))
        .await;
    assert_eq!(
        *lock(&notices),
        ["started", "ended"],
        "the own turn's end ends it"
    );
    Ok(())
}

#[tokio::test]
async fn own_work_of_the_prompt_turn_ends_with_the_prompt() -> std::io::Result<()> {
    let (fixture, notices) = recording()?;
    let shared = &fixture.shared;
    shared
        .tell_own_work_started(Some("prompt-1".to_owned()))
        .await;
    shared
        .end_own_work_with_prompt(Some("prompt-1"), Ok(StopReason::EndTurn))
        .await;
    assert_eq!(*lock(&notices), ["started", "ended"]);
    Ok(())
}

#[tokio::test]
async fn own_work_without_a_prompt_id_ends_with_the_prompt() -> std::io::Result<()> {
    let (fixture, notices) = recording()?;
    let shared = &fixture.shared;
    shared.tell_own_work_started(None).await;
    shared
        .end_own_work_with_prompt(Some("prompt-1"), Ok(StopReason::EndTurn))
        .await;
    assert_eq!(*lock(&notices), ["started", "ended"]);
    Ok(())
}

#[tokio::test]
async fn own_work_beside_a_message_ends_when_claude_code_ends() -> std::io::Result<()> {
    let (fixture, notices) = recording()?;
    let shared = &fixture.shared;
    let Ok(_turn) = shared.turns().begin() else {
        panic!("no turn runs yet");
    };
    shared.begin_turn().await;
    shared.tell_own_work_started(None).await;
    shared.agent_ended("Claude Code ended.".to_owned()).await;
    assert_eq!(
        *lock(&notices),
        ["started", "ended"],
        "Claude Code ended, so the work that ran beside the message ends too"
    );
    Ok(())
}
