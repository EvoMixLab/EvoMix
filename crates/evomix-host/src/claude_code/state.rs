//! What the tasks of one Claude Code session share: updates, tools, shown text and turns.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex, PoisonError};

use agent_client_protocol::v1::schema::{
    ContentBlock, ContentChunk, MessageId, SessionUpdate, TextContent,
};
use tokio::sync::watch;

use crate::acp::driver::DriverErrorKind;
use crate::acp::outgoing::UpdateSender;
use crate::acp::tools::ToolHandle;
use crate::claude_pty::display::DisplayOrder;
use crate::claude_pty::transcript::ToolResult;

use crate::claude_code::messages::Outgoing;
use crate::claude_code::text::{CleanedText, same_message};
use crate::claude_code::transcript::Tailer;
use crate::claude_code::turn::{Fault, TurnEnd, Turns};
use crate::claude_code::turn_end::TurnState;
use crate::claude_code::writer::Writer;

pub(super) fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the hook consumer, the transcript tailer, the timers and a prompt share.
pub(crate) struct Shared {
    pub(crate) updates: UpdateSender,
    pub(crate) tools: ToolHandle,
    pub(crate) writer: Writer,
    transcript_path: PathBuf,
    display: Mutex<DisplayOrder>,
    /// The text and the end of the running turn; one lock keeps their pieces in order on the wire.
    turn: tokio::sync::Mutex<TurnState>,
    /// Turns every time the turn state changes, to wake the timers.
    changed: watch::Sender<u64>,
    turns: Arc<Turns>,
    tailer: Mutex<Option<Tailer>>,
    fault: Mutex<Option<Fault>>,
    ended: Mutex<Option<String>>,
    end_signal: watch::Sender<Option<String>>,
    /// Counts the messages Claude Code has accepted with its `UserPromptSubmit`.
    accepted: watch::Sender<u64>,
    /// Counts the terminal's `state=working` reports.
    working: watch::Sender<u64>,
    /// Counts the HTTP hook events that reached EvoMix after the session was ready.
    hooks: watch::Sender<u64>,
    /// Counts the transcript rows of the person that were read while a message was pending.
    taken: watch::Sender<u64>,
    /// The message a prompt has pasted and waits to be accepted, as it was sent.
    pending: Mutex<Option<Pending>>,
    /// Interrupt hooks that have come; a cancel reads it to tell whether a stop came after a Ctrl+C.
    interrupts: AtomicU64,
}

/// A message that waits for Claude Code to accept it.
struct Pending {
    text: CleanedText,
    /// A `user` row of the person was read from the transcript: Claude Code took the message.
    taken: bool,
}

impl Shared {
    pub(crate) fn new(
        updates: UpdateSender,
        tools: ToolHandle,
        writer: Writer,
        transcript_path: PathBuf,
    ) -> Self {
        let (end_signal, _) = watch::channel(None);
        let (changed, _) = watch::channel(0_u64);
        let (accepted, _) = watch::channel(0_u64);
        let (working, _) = watch::channel(0_u64);
        let (hooks, _) = watch::channel(0_u64);
        let (taken, _) = watch::channel(0_u64);
        Self {
            updates,
            tools,
            writer,
            transcript_path,
            display: Mutex::new(DisplayOrder::default()),
            turn: tokio::sync::Mutex::new(TurnState::default()),
            changed,
            turns: Arc::new(Turns::default()),
            tailer: Mutex::new(None),
            fault: Mutex::new(None),
            ended: Mutex::new(None),
            end_signal,
            accepted,
            working,
            hooks,
            taken,
            pending: Mutex::new(None),
            interrupts: AtomicU64::new(0),
        }
    }

    /// A prompt pasted `text` and waits for Claude Code's `UserPromptSubmit` for it.
    pub(crate) fn expect_prompt(&self, text: &CleanedText) {
        *lock(&self.pending) = Some(Pending {
            text: text.clone(),
            taken: false,
        });
    }

    /// The prompt is over, so no hook or row can take the message any more.
    pub(crate) fn clear_prompt(&self) {
        *lock(&self.pending) = None;
    }

    /// Claude Code's `UserPromptSubmit` arrived with the text it took. It accepts the message
    /// that was sent only when the text is that message: work Claude Code started itself reports
    /// a prompt of its own, and its hook must not stop the send key from being pressed.
    pub(crate) fn prompt_accepted(&self, reported: Option<&str>) {
        let pending = lock(&self.pending);
        let Some(pending) = pending.as_ref() else {
            return;
        };
        if reported.is_some_and(|text| same_message(&pending.text, text)) {
            self.accepted.send_modify(|count| *count += 1);
        }
    }

    /// A transcript row with the text of the person was read: Claude Code took the pending
    /// message when the text is that message. A person can write in the terminal while a message
    /// waits, and that row is not the message. Returns whether the row is the pending message.
    pub(crate) fn mark_taken(&self, text: &str) -> bool {
        let mut pending = lock(&self.pending);
        let Some(pending) = pending.as_mut() else {
            return false;
        };
        if !pending.taken && same_message(&pending.text, text) {
            pending.taken = true;
            self.taken.send_modify(|count| *count += 1);
            true
        } else {
            false
        }
    }

    /// How many lines of the running turn's transcript could not be read.
    pub(crate) async fn turn_unreadable(&self) -> usize {
        self.turn.lock().await.unreadable_lines()
    }

    /// Whether the pending message reached the transcript.
    pub(crate) fn prompt_taken(&self) -> bool {
        lock(&self.pending)
            .as_ref()
            .is_some_and(|pending| pending.taken)
    }

    /// Counts the messages Claude Code has accepted so far; a prompt waits for the count to grow.
    pub(crate) fn acceptance(&self) -> watch::Receiver<u64> {
        self.accepted.subscribe()
    }

    /// Counts the terminal's `state=working` reports so far; a prompt waits for the count to grow.
    pub(crate) fn working_reports(&self) -> watch::Receiver<u64> {
        self.working.subscribe()
    }

    /// Counts the HTTP hook events that reached EvoMix so far; a prompt waits for the count to grow.
    pub(crate) fn http_hook_reports(&self) -> watch::Receiver<u64> {
        self.hooks.subscribe()
    }

    /// An HTTP hook event of Claude Code reached EvoMix. `SessionStart` comes through the command
    /// bridge and says nothing about whether the HTTP hooks are allowed.
    pub(crate) fn http_hook_arrived(&self) {
        self.hooks.send_modify(|count| *count += 1);
    }

    /// Counts the transcript rows of the person read while a message was pending.
    pub(crate) fn taken_reports(&self) -> watch::Receiver<u64> {
        self.taken.subscribe()
    }

    pub(crate) fn turns(&self) -> &Arc<Turns> {
        &self.turns
    }

    pub(crate) fn attach_tailer(&self, tailer: Tailer) {
        *lock(&self.tailer) = Some(tailer);
    }

    pub(crate) fn transcript_path(&self) -> &Path {
        &self.transcript_path
    }

    pub(crate) fn set_fault(&self, kind: &str, detail: String, message: String) {
        let mut fault = lock(&self.fault);
        if fault.is_none() {
            *fault = Some(Fault {
                kind: kind.to_owned(),
                detail,
                message,
            });
        }
    }

    /// Ends the running turn with a fault that stays for the life of the session.
    pub(crate) fn fail(&self, kind: &str, detail: String, message: String) {
        self.set_fault(kind, detail.clone(), message.clone());
        self.turns().end(TurnEnd::Fault(Fault {
            kind: kind.to_owned(),
            detail,
            message,
        }));
    }

    /// Wakes the hook consumer to end the session because Claude Code has ended.
    pub(crate) fn announce_end(&self, detail: String) {
        let _ = self.end_signal.send(Some(detail));
    }

    /// A watch that turns to how Claude Code ended once it has.
    pub(crate) fn end_watch(&self) -> watch::Receiver<Option<String>> {
        self.end_signal.subscribe()
    }

    pub(crate) fn is_ended(&self) -> bool {
        lock(&self.ended).is_some()
    }

    pub(crate) fn fault(&self) -> Option<Fault> {
        lock(&self.fault).clone()
    }

    pub(super) async fn emit(&self, outgoing: Vec<Outgoing>) {
        for item in outgoing {
            let mut content = ContentChunk::new(ContentBlock::Text(TextContent::new(item.text)));
            content = content.message_id(MessageId::new(item.message_id));
            if item.withdrawn {
                let mut meta = serde_json::Map::new();
                meta.insert("evomix/withdrawn".to_owned(), serde_json::Value::Bool(true));
                content = content.meta(meta);
            }
            self.send(SessionUpdate::AgentMessageChunk(content)).await;
        }
    }

    /// Tells the client about something that went wrong without failing the session. The one
    /// place to switch once `UpdateSender::problem` lands with the ACP server's next pull request.
    pub(super) fn problem(&self, kind: &str, detail: String) {
        tracing::warn!(kind, %detail, "the client cannot be told about this problem yet");
    }

    pub(super) async fn thought(&self, text: &str) {
        self.send(SessionUpdate::AgentThoughtChunk(chunk(text)))
            .await;
    }

    pub(super) async fn complete(&self, result: &ToolResult) {
        self.tools
            .complete_tool(&result.tool_use_id, result.is_error, &result.text, None)
            .await;
    }

    pub(super) async fn send(&self, update: SessionUpdate) {
        if let Err(error) = self.updates.send(update).await {
            if matches!(error.kind, DriverErrorKind::Cancelled) {
                // The connection is closed, so nobody is left to tell.
                return;
            }
            let detail = format!("a session update could not be sent ({})", error.message);
            // An update the server does not pass on is never dropped; it counts as a lost event.
            self.fail(
                "hook_fault",
                detail.clone(),
                format!(
                    "{detail}, so EvoMix no longer knows this session's state. Close the session and open it again; the conversation is complete in Claude Code's record."
                ),
            );
        }
    }
}

pub(super) fn chunk(text: &str) -> ContentChunk {
    ContentChunk::new(ContentBlock::Text(TextContent::new(text)))
}

mod text;
mod timers;
mod turn;

pub(crate) use timers::{answer_timer, turn_reports, turn_timer};

#[cfg(test)]
mod tests;
