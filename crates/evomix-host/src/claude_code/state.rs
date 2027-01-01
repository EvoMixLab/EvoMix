//! What the tasks of one Claude Code session share: updates, tools, shown text and turns.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex, PoisonError};

use agent_client_protocol::v1::schema::{
    ContentBlock, ContentChunk, MessageId, SessionUpdate, StopReason, TextContent,
};
use tokio::sync::watch;

use crate::acp::driver::{DriverError, DriverErrorKind};
use crate::acp::outgoing::{OwnWorkEnd, UpdateSender};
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
    /// The prompt id that Claude Code gave the message it accepted for EvoMix, to know its late
    /// displays.
    our_prompt: Mutex<Option<String>>,
    /// Work that Claude Code started itself: whether its start was told to the client, and the
    /// prompt id that its first hook named.
    own: Mutex<OwnWork>,
    /// The prompt ids of turns that have ended, the oldest first: a late hook of them begins nothing.
    ended_prompts: Mutex<VecDeque<String>>,
}

/// The most ended prompt ids that are remembered; late hooks came seconds after their turn.
const KEPT_ENDED_PROMPTS: usize = 256;

/// What is known of the work that Claude Code started itself.
#[derive(Default)]
struct OwnWork {
    told: bool,
    prompt_id: Option<String>,
}

/// A message that waits for Claude Code to accept it.
struct Pending {
    text: CleanedText,
    /// A `user` row of the person was read from the transcript: Claude Code took the message.
    taken: bool,
    /// The client has heard that Claude Code took the message.
    told: bool,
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
            our_prompt: Mutex::new(None),
            own: Mutex::new(OwnWork::default()),
            ended_prompts: Mutex::new(VecDeque::new()),
        }
    }

    /// A prompt pasted `text` and waits for Claude Code's `UserPromptSubmit` for it.
    pub(crate) fn expect_prompt(&self, text: &CleanedText) {
        // A new message clears the prompt id of the last one, so its late displays cannot say this message was taken.
        *lock(&self.our_prompt) = None;
        *lock(&self.pending) = Some(Pending {
            text: text.clone(),
            taken: false,
            told: false,
        });
    }

    /// The prompt is over, so no hook or row can take the message any more.
    pub(crate) fn clear_prompt(&self) {
        *lock(&self.pending) = None;
    }

    /// Claude Code's `UserPromptSubmit` arrived with the text it took. It accepts the message
    /// that was sent only when the text is that message: work Claude Code started itself reports
    /// a prompt of its own, and its hook must not stop the send key from being pressed. Returns
    /// whether it accepted the message, and then `prompt_id` names the turn of that message.
    pub(crate) fn prompt_accepted(&self, prompt_id: Option<&str>, reported: Option<&str>) -> bool {
        let pending = lock(&self.pending);
        let Some(pending) = pending.as_ref() else {
            return false;
        };
        if reported.is_some_and(|text| same_message(&pending.text, text)) {
            *lock(&self.our_prompt) = prompt_id.map(str::to_owned);
            self.accepted.send_modify(|count| *count += 1);
            true
        } else {
            false
        }
    }

    /// Whether a prompt of EvoMix is in flight: one holds the turn slot, or a message is being sent.
    pub(crate) fn prompt_in_flight(&self) -> bool {
        self.turns().holds_slot() || lock(&self.pending).is_some()
    }

    /// Work that Claude Code started itself begins: the client is told before any update of it
    /// goes out. `prompt_id` is the one that its first hook named. A late hook of a turn that has
    /// ended, or of the message that Claude Code answered for EvoMix, begins nothing.
    pub(crate) async fn own_work_begins(&self, prompt_id: Option<String>) {
        if let Some(id) = prompt_id.as_deref()
            && (lock(&self.our_prompt).as_deref() == Some(id) || self.prompt_ended(id))
        {
            return;
        }
        let mut turn = self.turn.lock().await;
        if self.prompt_in_flight() {
            // Work that runs beside a message that is still being sent has no turn of its own yet.
            if prompt_id.is_some() {
                self.tell_own_work_started(prompt_id).await;
            }
            return;
        }
        if !turn.begin_own() {
            return;
        }
        self.tell_own_work_started(prompt_id).await;
    }

    /// Whether the turn with `prompt_id` has ended, so a late hook of it begins nothing.
    fn prompt_ended(&self, prompt_id: &str) -> bool {
        lock(&self.ended_prompts)
            .iter()
            .any(|ended| ended == prompt_id)
    }

    /// Remembers the prompt ids of the turn that ended, so a late hook of it begins nothing.
    pub(crate) fn remember_prompt_ended(&self, prompt_id: Option<&str>) {
        self.remember_ended(prompt_id);
        self.remember_ended(self.own_prompt_id().as_deref());
        self.remember_ended(lock(&self.our_prompt).as_deref());
    }

    fn remember_ended(&self, prompt_id: Option<&str>) {
        let Some(prompt_id) = prompt_id.filter(|id| !id.is_empty()) else {
            return;
        };
        let mut ended = lock(&self.ended_prompts);
        if ended.iter().any(|known| known == prompt_id) {
            return;
        }
        if ended.len() == KEPT_ENDED_PROMPTS {
            ended.pop_front();
        }
        ended.push_back(prompt_id.to_owned());
    }

    /// Ends own work that belongs to the prompt turn with `prompt_id`, with that turn's outcome;
    /// work that began after the turn ended keeps running.
    pub(crate) async fn end_own_work_with_prompt(
        &self,
        prompt_id: Option<&str>,
        outcome: Result<StopReason, DriverError>,
    ) {
        let belongs = match (prompt_id, self.own_prompt_id()) {
            (Some(id), Some(own)) => id == own,
            _ => true,
        };
        if belongs {
            self.tell_own_work_ended(outcome).await;
        }
    }

    /// Tells the client that work which Claude Code started itself has begun, unless it was told
    /// already. Callers hold the turn lock where the notice must come before an update.
    pub(super) async fn tell_own_work_started(&self, prompt_id: Option<String>) {
        {
            let mut own = lock(&self.own);
            if own.told {
                if own.prompt_id.is_none() {
                    own.prompt_id = prompt_id;
                }
                return;
            }
            own.told = true;
            own.prompt_id = prompt_id;
        }
        if let Err(error) = self.updates.own_work_started().await {
            self.undelivered("a notice", error);
        }
    }

    /// Tells the client how the work that Claude Code started itself ended, if its start was told.
    pub(super) async fn tell_own_work_ended(&self, outcome: Result<StopReason, DriverError>) {
        {
            let mut own = lock(&self.own);
            if !own.told {
                return;
            }
            own.told = false;
            own.prompt_id = None;
        }
        let end = match outcome {
            Ok(stop_reason) => OwnWorkEnd::Stopped { stop_reason },
            Err(error) => OwnWorkEnd::Failed { error },
        };
        if let Err(error) = self.updates.own_work_ended(end).await {
            self.undelivered("a notice", error);
        }
    }

    /// The prompt id that the hooks of the running work named, if any.
    pub(super) fn own_prompt_id(&self) -> Option<String> {
        lock(&self.own).prompt_id.clone()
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
            self.undelivered("a session update", error);
        }
    }

    /// Tells the client that Claude Code has the message in its transcript, once.
    pub(super) async fn taken(&self) {
        {
            let mut pending = lock(&self.pending);
            let Some(pending) = pending.as_mut() else {
                return;
            };
            if pending.told {
                return;
            }
            pending.told = true;
        }
        if let Err(error) = self.updates.message_taken().await {
            self.undelivered("a notice", error);
        }
    }

    /// A message of EvoMix is being answered before its transcript row was read: the client hears
    /// that Claude Code has taken it before the first update of its answer goes out.
    pub(super) async fn taken_before_update(&self, prompt_id: &str) {
        if lock(&self.our_prompt).as_deref() != Some(prompt_id) {
            return;
        }
        self.taken().await;
    }

    /// An update or a notice the server does not pass on is never dropped; it counts as a lost event.
    fn undelivered(&self, what: &str, error: DriverError) {
        if matches!(error.kind, DriverErrorKind::Cancelled) {
            // The connection is closed, so nobody is left to tell.
            return;
        }
        let detail = format!("{what} could not be sent ({})", error.message);
        self.fail(
            "hook_fault",
            detail.clone(),
            format!(
                "{detail}, so EvoMix no longer knows this session's state. Close the session and open it again; the conversation is complete in Claude Code's record."
            ),
        );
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
