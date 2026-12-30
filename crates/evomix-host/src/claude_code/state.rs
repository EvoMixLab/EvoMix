//! What the tasks of one Claude Code session share: updates, tools, shown text and turns.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use agent_client_protocol::v1::schema::{
    ContentBlock, ContentChunk, MessageId, SessionUpdate, TextContent,
};
use tokio::sync::watch;

use crate::acp::driver::DriverErrorKind;
use crate::acp::outgoing::UpdateSender;
use crate::acp::tools::ToolHandle;
use crate::claude_pty::display::{Batch, Chunk, DisplayOrder};
use crate::claude_pty::transcript::{Block, Record, ToolResult};

use crate::claude_code::messages::{Messages, Outgoing};
use crate::claude_code::transcript::Tailer;
use crate::claude_code::turn::{TurnEnd, Turns};
use crate::claude_code::writer::Writer;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the hook consumer, the transcript tailer and a prompt share.
pub(crate) struct Shared {
    pub(crate) updates: UpdateSender,
    pub(crate) tools: ToolHandle,
    pub(crate) writer: Writer,
    display: Mutex<DisplayOrder>,
    messages: Mutex<Messages>,
    /// Turns every time the messages or answers change, to wake the answer timer.
    changed: watch::Sender<u64>,
    turns: Arc<Turns>,
    tailer: Mutex<Option<Tailer>>,
    fault: Mutex<Option<String>>,
    ended: Mutex<Option<String>>,
    end_signal: watch::Sender<Option<String>>,
}

impl Shared {
    pub(crate) fn new(updates: UpdateSender, tools: ToolHandle, writer: Writer) -> Self {
        let (end_signal, _) = watch::channel(None);
        let (changed, _) = watch::channel(0_u64);
        Self {
            updates,
            tools,
            writer,
            display: Mutex::new(DisplayOrder::default()),
            messages: Mutex::new(Messages::default()),
            changed,
            turns: Arc::new(Turns::default()),
            tailer: Mutex::new(None),
            fault: Mutex::new(None),
            ended: Mutex::new(None),
            end_signal,
        }
    }

    pub(crate) fn turns(&self) -> &Arc<Turns> {
        &self.turns
    }

    pub(crate) fn attach_tailer(&self, tailer: Tailer) {
        *lock(&self.tailer) = Some(tailer);
    }

    /// Starts the text of a new turn.
    pub(crate) fn begin_turn_text(&self) {
        self.update(|messages| {
            *messages = Messages::default();
            Vec::new()
        });
    }

    /// Reads what the transcript holds now.
    pub(crate) async fn catch_up(&self) {
        let tailer = lock(&self.tailer).clone();
        if let Some(tailer) = tailer {
            tailer.catch_up().await;
        }
    }

    /// Shows one `MessageDisplay` batch: sends the text that is now in order.
    pub(crate) async fn on_display(&self, batch: Batch) {
        let chunks = lock(&self.display).push(batch);
        self.show(chunks).await;
    }

    /// Ends the display of the turn of `prompt_id`: gives out what still waits as incomplete.
    pub(crate) async fn end_display(&self, prompt_id: &str) {
        let chunks = lock(&self.display).flush(prompt_id);
        self.show(chunks).await;
    }

    async fn show(&self, chunks: Vec<Chunk>) {
        for chunk in chunks {
            let outgoing = match chunk {
                Chunk::Text { message_id, text } => {
                    self.update(|messages| messages.shown(&message_id, &text))
                }
                Chunk::Finished { message_id } => {
                    let now = Instant::now();
                    self.update(|messages| messages.finished(&message_id, now))
                }
                Chunk::Incomplete { message_id } => {
                    tracing::warn!(%message_id, "a message ended without its final display batch");
                    Vec::new()
                }
            };
            self.emit(outgoing).await;
        }
    }

    /// Takes one line of the transcript: thoughts, tool calls and results, and the text of answers.
    pub(crate) async fn on_record(&self, record: Record) {
        match record {
            Record::Assistant {
                message_id, blocks, ..
            } => self.on_assistant(&message_id, blocks).await,
            Record::ToolResults { results, .. } => {
                for result in results {
                    self.complete(&result).await;
                }
            }
            Record::User { .. } => {}
        }
    }

    async fn on_assistant(&self, message_id: &str, blocks: Vec<Block>) {
        for block in blocks {
            match block {
                Block::Text(text) => self.answer(message_id, &text).await,
                Block::Thinking(text) => self.thought(&text).await,
                Block::ToolUse(tool) => {
                    self.tools
                        .bind_tool_use(&tool.id, &tool.name, &tool.input)
                        .await;
                }
                Block::ToolResult(result) => self.complete(&result).await,
                Block::Other(_) => {}
            }
        }
    }

    async fn answer(&self, message_id: &str, text: &str) {
        let now = Instant::now();
        let outgoing = self.update(|messages| messages.answer_text(message_id, text, now));
        self.emit(outgoing).await;
    }

    /// The turn ended: `normal` for its normal end, false after an error or a stop.
    pub(crate) async fn finish_turn(&self, normal: bool) {
        let outgoing = self.update(|messages| messages.turn_end(normal));
        self.emit(outgoing).await;
    }

    /// When the next answer without a message falls due, to wake [`answer_timer`].
    pub(crate) fn next_answer_deadline(&self) -> Option<Instant> {
        lock(&self.messages).next_deadline()
    }

    /// A watch that turns every time the messages or answers change.
    pub(crate) fn answers_watch(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }

    /// Sends answers that have waited a second without a message, from the transcript.
    pub(crate) async fn answers_due(&self) {
        let now = Instant::now();
        let outgoing = self.update(|messages| messages.due(now));
        self.emit(outgoing).await;
    }

    pub(crate) fn set_fault(&self, reason: String) {
        let mut fault = lock(&self.fault);
        if fault.is_none() {
            *fault = Some(reason);
        }
    }

    /// Ends the running turn with a fault that stays for the life of the session.
    pub(crate) fn fail(&self, reason: String) {
        self.set_fault(reason.clone());
        self.turns().end(TurnEnd::Fault(reason));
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

    /// Claude Code has ended: first gives out what the transcript still has, then ends the running
    /// turn with the reason.
    pub(crate) async fn agent_ended(&self, detail: String) {
        let chunks = lock(&self.display).flush_all();
        self.show(chunks).await;
        self.catch_up().await;
        self.finish_turn(false).await;
        *lock(&self.ended) = Some(detail.clone());
        self.turns().end(TurnEnd::AgentEnded(detail));
    }

    pub(crate) fn fault(&self) -> Option<String> {
        lock(&self.fault).clone()
    }

    fn update(&self, apply: impl FnOnce(&mut Messages) -> Vec<Outgoing>) -> Vec<Outgoing> {
        let outgoing = apply(&mut lock(&self.messages));
        self.changed.send_modify(|count| *count += 1);
        outgoing
    }

    async fn emit(&self, outgoing: Vec<Outgoing>) {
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

    async fn thought(&self, text: &str) {
        self.send(SessionUpdate::AgentThoughtChunk(chunk(text)))
            .await;
    }

    async fn complete(&self, result: &ToolResult) {
        self.tools
            .complete_tool(&result.tool_use_id, result.is_error, &result.text, None)
            .await;
    }

    async fn send(&self, update: SessionUpdate) {
        if let Err(error) = self.updates.send(update).await {
            if matches!(error.kind, DriverErrorKind::Cancelled) {
                // The connection is closed, so nobody is left to tell.
                return;
            }
            self.fail(format!(
                "a session update could not be sent: {}",
                error.message
            ));
        }
    }
}

/// Sends an answer that has waited a second without a message, from the transcript.
pub(crate) async fn answer_timer(shared: Arc<Shared>) {
    let mut changed = shared.answers_watch();
    loop {
        let Some(deadline) = shared.next_answer_deadline() else {
            if changed.changed().await.is_err() {
                break;
            }
            continue;
        };
        let sleep = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline));
        tokio::select! {
            () = sleep => shared.answers_due().await,
            result = changed.changed() => {
                if result.is_err() {
                    break;
                }
            }
        }
    }
}

fn chunk(text: &str) -> ContentChunk {
    ContentChunk::new(ContentBlock::Text(TextContent::new(text)))
}

#[cfg(test)]
mod tests;
