//! What the tasks of one Claude Code session share: updates, tools, shown text and turns.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use agent_client_protocol::v1::schema::{ContentBlock, ContentChunk, SessionUpdate, TextContent};
use tokio::sync::watch;

use crate::acp::driver::DriverErrorKind;
use crate::acp::outgoing::UpdateSender;
use crate::acp::tools::ToolHandle;
use crate::claude_pty::display::{Batch, Chunk, DisplayOrder};
use crate::claude_pty::transcript::{Block, Record, ToolResult};

use crate::claude_code::transcript::Tailer;
use crate::claude_code::turn::{TurnEnd, Turns};
use crate::claude_code::writer::Writer;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The text of the running turn: what was shown, in the order each message first showed text, and
/// the text blocks of the transcript, in order. The ids do not match, so the two pair by order.
#[derive(Default)]
struct Texts {
    order: Vec<String>,
    shown: HashMap<String, String>,
    transcript: Vec<String>,
}

impl Texts {
    fn add(&mut self, message_id: &str, text: &str) {
        if !self.shown.contains_key(message_id) {
            self.order.push(message_id.to_owned());
            self.shown.insert(message_id.to_owned(), String::new());
        }
        if let Some(shown) = self.shown.get_mut(message_id) {
            shown.push_str(text);
        }
    }

    /// What the transcript has past what was shown, for each shown message in order.
    fn tails(&self) -> Vec<(String, String)> {
        let mut tails = Vec::new();
        for (index, message_id) in self.order.iter().enumerate() {
            let shown = self.shown.get(message_id).map_or("", String::as_str);
            let Some(block) = self.transcript.get(index) else {
                tracing::warn!(%message_id, "the transcript has no text for a shown message");
                continue;
            };
            if block == shown {
                continue;
            }
            if !block.starts_with(shown) {
                tracing::warn!(
                    %message_id,
                    "the shown text is not the start of the transcript text"
                );
                continue;
            }
            tails.push((message_id.clone(), block[shown.len()..].to_owned()));
        }
        tails
    }
}

/// What the hook consumer, the transcript tailer and a prompt share.
pub(crate) struct Shared {
    pub(crate) updates: UpdateSender,
    pub(crate) tools: ToolHandle,
    pub(crate) writer: Writer,
    display: Mutex<DisplayOrder>,
    texts: Mutex<Texts>,
    turns: Arc<Turns>,
    tailer: Mutex<Option<Tailer>>,
    fault: Mutex<Option<String>>,
    ended: Mutex<Option<String>>,
    end_signal: watch::Sender<Option<String>>,
}

impl Shared {
    pub(crate) fn new(updates: UpdateSender, tools: ToolHandle, writer: Writer) -> Self {
        let (end_signal, _) = watch::channel(None);
        Self {
            updates,
            tools,
            writer,
            display: Mutex::new(DisplayOrder::default()),
            texts: Mutex::new(Texts::default()),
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
        *lock(&self.texts) = Texts::default();
    }

    /// Reads what the transcript holds now, so that the end of a turn reconciles with all of it.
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
            match chunk {
                Chunk::Text { message_id, text } => self.say(&message_id, &text).await,
                Chunk::Incomplete { message_id } => {
                    tracing::warn!(%message_id, "a message ended without its final display batch");
                }
                Chunk::Finished { .. } => {}
            }
        }
    }

    /// Takes one line of the transcript: thoughts, tool calls and results, and the text to reconcile with.
    pub(crate) async fn on_record(&self, record: Record) {
        match record {
            Record::Assistant { blocks, .. } => self.on_assistant(blocks).await,
            Record::ToolResults { results, .. } => {
                for result in results {
                    self.complete(&result).await;
                }
            }
            Record::User { .. } => {}
        }
    }

    async fn on_assistant(&self, blocks: Vec<Block>) {
        for block in blocks {
            match block {
                Block::Text(text) => lock(&self.texts).transcript.push(text),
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

    /// Appends to each shown message the text that the transcript has past what was shown.
    pub(crate) async fn reconcile(&self) {
        let tails = lock(&self.texts).tails();
        for (message_id, tail) in tails {
            self.say(&message_id, &tail).await;
        }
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
        self.catch_up().await;
        let chunks = lock(&self.display).flush_all();
        self.show(chunks).await;
        self.reconcile().await;
        *lock(&self.ended) = Some(detail.clone());
        self.turns().end(TurnEnd::AgentEnded(detail));
    }

    pub(crate) fn fault(&self) -> Option<String> {
        lock(&self.fault).clone()
    }

    /// Sends a piece of an assistant message and remembers it for the reconciliation.
    async fn say(&self, message_id: &str, text: &str) {
        lock(&self.texts).add(message_id, text);
        self.send(SessionUpdate::AgentMessageChunk(chunk(text)))
            .await;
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

fn chunk(text: &str) -> ContentChunk {
    ContentChunk::new(ContentBlock::Text(TextContent::new(text)))
}

#[cfg(test)]
mod tests;
