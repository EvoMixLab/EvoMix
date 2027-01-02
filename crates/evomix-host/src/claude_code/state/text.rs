//! The text of a turn: shown messages, transcript answers, and the lock that keeps their pieces in
//! order on the wire.

use std::time::Instant;

use agent_client_protocol::v1::schema::StopReason;

use crate::acp::driver::DriverError;
use crate::acp::turn::{TurnEndSignal, map_turn_end};
use crate::claude_pty::display::{Batch, Chunk};
use crate::claude_pty::transcript::{Block, FailedMcpServer, Record};

use crate::claude_code::state::{Shared, lock};
use crate::claude_code::turn::TurnEnd;
use crate::claude_code::turn_end::EndKind;
use crate::claude_code::{failure, failure_advice, fault_failure};

impl Shared {
    /// Starts a new turn: the text of the last one is gone, and rows of it count for nothing until
    /// this turn's `user` row stands before them.
    pub(crate) async fn begin_turn(&self) {
        let mut turn = self.turn.lock().await;
        turn.begin();
        self.turns().mark_begun();
        self.changed.send_modify(|count| *count += 1);
    }

    /// The turn that ended was work Claude Code started itself, while a message was still being
    /// sent: its text is settled like any other turn's, a turn for the message begins, and the
    /// client hears how that work ended.
    pub(crate) async fn finish_other_work(&self, end: &TurnEnd) {
        let normal = end.other_work().unwrap_or(false);
        if let Some(prompt_id) = self.end_prompt_id(end) {
            self.end_display(&prompt_id).await;
        }
        {
            let mut turn = self.turn.lock().await;
            let unreadable = turn.unreadable_lines();
            let outgoing = turn.messages.turn_end(normal, unreadable > 0);
            turn.begin_after_other_work();
            self.turns().clear_end();
            self.changed.send_modify(|count| *count += 1);
            self.emit(outgoing).await;
            if unreadable > 0 {
                self.problem("transcript_unreadable", missing_lines_detail(unreadable));
            }
        }
        self.remember_prompt_ended(end.prompt_id());
        let outcome = self.own_outcome(end);
        self.tell_own_work_ended(outcome).await;
    }

    /// The end of a turn that Claude Code started itself, with no prompt of EvoMix in flight: its
    /// text is settled, and the client hears how it ended after its last update.
    pub(crate) async fn finish_own_work(&self, end: TurnEnd) {
        let normal = matches!(
            &end,
            TurnEnd::Signal {
                signal: TurnEndSignal::Stop { .. },
                ..
            }
        );
        let outcome = self.own_outcome(&end);
        self.remember_prompt_ended(end.prompt_id());
        if let Some(prompt_id) = self.end_prompt_id(&end) {
            self.end_display(&prompt_id).await;
        }
        self.finish_turn(normal).await;
        self.tell_own_work_ended(outcome).await;
    }

    /// How a turn that Claude Code started itself ended, in the forms that a prompt gets.
    pub(crate) fn own_outcome(&self, end: &TurnEnd) -> Result<StopReason, DriverError> {
        match end {
            TurnEnd::Signal { signal, .. } => {
                map_turn_end(signal, false).map(|outcome| outcome.stop_reason)
            }
            TurnEnd::NotSaved { .. } => Err(failure_advice(
                "not_saved",
                self.not_saved_detail(),
                "Check that the disk has free space and that the folder is writable, then try again.",
            )),
            TurnEnd::Fault(fault) => Err(fault_failure(fault)),
            TurnEnd::AgentEnded(detail) => Err(failure("agent_ended", detail.clone())),
        }
    }

    /// The prompt whose display waits for its end: the one that the end named, else the one of
    /// the hooks of the running work.
    fn end_prompt_id(&self, end: &TurnEnd) -> Option<String> {
        end.prompt_id()
            .map(str::to_owned)
            .or_else(|| self.own_prompt_id())
    }

    /// The turn could not be sent to Claude Code, so nothing runs.
    pub(crate) async fn abandon_turn(&self) {
        self.turn.lock().await.abandon();
        self.changed.send_modify(|count| *count += 1);
    }

    /// The turn ended: `normal` for its normal end, false after an error or a stop.
    pub(crate) async fn finish_turn(&self, normal: bool) {
        let mut turn = self.turn.lock().await;
        let unreadable = turn.finish();
        let outgoing = turn.messages.turn_end(normal, unreadable > 0);
        self.changed.send_modify(|count| *count += 1);
        self.emit(outgoing).await;
        if unreadable > 0 {
            self.problem("transcript_unreadable", missing_lines_detail(unreadable));
        }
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
        let prompt_id = batch.prompt_id.clone();
        let chunks = lock(&self.display).push(batch);
        if !chunks.is_empty() {
            self.taken_before_update(&prompt_id).await;
        }
        self.show(chunks).await;
    }

    /// Ends the display of the turn of `prompt_id`: gives out what still waits as incomplete.
    pub(crate) async fn end_display(&self, prompt_id: &str) {
        let chunks = lock(&self.display).flush(prompt_id);
        if !chunks.is_empty() {
            self.taken_before_update(prompt_id).await;
        }
        self.show(chunks).await;
    }

    async fn show(&self, chunks: Vec<Chunk>) {
        let mut turn = self.turn.lock().await;
        for chunk in chunks {
            let outgoing = match chunk {
                Chunk::Text { message_id, text } => turn.messages.shown(&message_id, &text),
                Chunk::Finished { message_id } => {
                    let now = Instant::now();
                    turn.messages.finished(&message_id, now)
                }
                Chunk::Incomplete { message_id } => {
                    tracing::warn!(%message_id, "a message ended without its final display batch");
                    Vec::new()
                }
            };
            self.changed.send_modify(|count| *count += 1);
            self.emit(outgoing).await;
        }
    }

    /// Takes one line of the transcript: the turn's boundaries, thoughts, tool calls and results,
    /// and the text of answers. A row that stands before a `user` row is a late row of the turn
    /// before, and counts for nothing.
    pub(crate) async fn on_record(&self, record: Record) {
        match record {
            Record::Assistant {
                message_id, blocks, ..
            } => {
                if self.text_open().await {
                    self.on_assistant(&message_id, blocks).await;
                }
            }
            Record::ToolResults { results, text, .. } => {
                if let Some(text) = text.as_deref()
                    && self.mark_taken(text)
                {
                    self.taken().await;
                }
                if self.text_open().await {
                    for result in results {
                        self.complete(&result).await;
                    }
                }
            }
            Record::User { text, .. } => {
                let ours = self.mark_taken(&text);
                if ours {
                    self.taken().await;
                }
                self.on_user_row(ours).await;
            }
            Record::Prompt { .. } => self.on_user_row(false).await,
            Record::TurnEnd(row) => self.on_turn_row(EndKind::of_row(row)).await,
            Record::FailedMcpServers(servers) => {
                for server in &servers {
                    report_failed_mcp_server(server);
                }
            }
        }
    }

    /// Whether rows now count: a `user` row stands before them, of the running turn or of a turn
    /// Claude Code started itself.
    async fn text_open(&self) -> bool {
        self.turn.lock().await.text_open()
    }

    async fn on_assistant(&self, message_id: &str, blocks: Vec<Block>) {
        for block in blocks {
            match block {
                Block::Text(text) => self.answer(message_id, &text).await,
                Block::Thinking(text) => self.thought(&text).await,
                Block::ToolUse(tool) => {
                    self.tools
                        .bind_tool_use(&tool.id, &tool.name, &tool.input, None)
                        .await;
                }
                Block::ToolResult(result) => self.complete(&result).await,
                Block::Other(kind) => self.answer_other(message_id, &kind).await,
            }
        }
    }

    async fn answer(&self, message_id: &str, text: &str) {
        self.answer_piece(message_id, text, true).await;
    }

    /// A block of another type becomes its type in brackets, which the model did not write.
    async fn answer_other(&self, message_id: &str, kind: &str) {
        self.answer_piece(message_id, &format!("[{kind}]"), false)
            .await;
    }

    async fn answer_piece(&self, message_id: &str, text: &str, written: bool) {
        let mut turn = self.turn.lock().await;
        // An answer belongs to the turn whose `user` row stands before it.
        if !turn.text_open() {
            return;
        }
        let now = Instant::now();
        let outgoing = if written {
            turn.messages.answer_text(message_id, text, now)
        } else {
            turn.messages.answer_other(message_id, text, now)
        };
        self.changed.send_modify(|count| *count += 1);
        self.emit(outgoing).await;
    }

    /// Sends answers that have waited a second without a message, from the transcript.
    pub(crate) async fn answers_due(&self) {
        let mut turn = self.turn.lock().await;
        let now = Instant::now();
        let outgoing = turn.messages.due(now);
        self.changed.send_modify(|count| *count += 1);
        self.emit(outgoing).await;
    }

    /// When the next answer without a message falls due, to wake [`crate::claude_code::state::answer_timer`].
    pub(crate) async fn next_answer_deadline(&self) -> Option<Instant> {
        self.turn.lock().await.messages.next_deadline()
    }

    /// A watch that turns every time the turn state changes.
    pub(crate) fn answers_watch(&self) -> tokio::sync::watch::Receiver<u64> {
        self.changed.subscribe()
    }

    /// What happened to a turn Claude Code did not write to its transcript, without advice.
    pub(crate) fn not_saved_detail(&self) -> String {
        format!(
            "Claude Code did not save this turn to its transcript at {}.",
            self.transcript_path().display()
        )
    }

    /// Claude Code has ended: first gives out what the transcript still has, then ends the running
    /// turn with the reason. Work that Claude Code started itself ends with it, also while a
    /// message holds the turn.
    pub(crate) async fn agent_ended(&self, detail: String) {
        let chunks = lock(&self.display).flush_all();
        self.show(chunks).await;
        self.catch_up().await;
        *lock(&self.ended) = Some(detail.clone());
        let own = !self.turns().holds_slot() && self.turn.lock().await.is_active();
        if own {
            // Work that Claude Code started itself ends with it.
            self.finish_own_work(TurnEnd::AgentEnded(detail)).await;
        } else {
            let end = TurnEnd::AgentEnded(detail);
            let outcome = self.own_outcome(&end);
            self.finish_turn(false).await;
            // The client learns how the work beside the message ended before the prompt answers.
            self.tell_own_work_ended(outcome).await;
            self.turns().end(end);
        }
    }
}

/// Says that an MCP server did not connect. The client's notice for it comes with the problem
/// channel of the ACP server (line S1).
pub(super) fn report_failed_mcp_server(server: &FailedMcpServer) {
    tracing::warn!(
        server = %server.name,
        error_code = server.error_code.as_deref().unwrap_or_default(),
        error = server.error.as_deref().unwrap_or_default(),
        "an MCP server of the session did not connect"
    );
}

/// What the client is told when lines of the turn's transcript could not be read.
fn missing_lines_detail(count: usize) -> String {
    if count == 1 {
        "1 line of Claude Code's transcript could not be read; the turn went on without it."
            .to_owned()
    } else {
        format!(
            "{count} lines of Claude Code's transcript could not be read; the turn went on without them."
        )
    }
}
