//! A question that stands only in the terminal. The client sees a permission request whose only choice is `stop`.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::task::{Context, Poll, Waker};

use agent_client_protocol::v1::schema::{
    PermissionOption, PermissionOptionId, PermissionOptionKind, RequestPermissionOutcome,
    RequestPermissionRequest, RequestPermissionResponse, SessionId, ToolCallUpdate,
    ToolCallUpdateFields, ToolKind,
};
use agent_client_protocol::{
    Error as AcpError, is_connection_terminated, is_incoming_transport_closed,
};
use evomix_protocol::Why;
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::acp::driver::{BoxFuture, DriverError};
use crate::acp::outgoing::UpdateSender;
use crate::acp::permission_flow::FlowInner;
use crate::acp::permissions::{PermissionChannel, is_request_cancelled};
use crate::acp::token;

const STOP_OPTION: &str = "stop";
const QUESTION_TITLE: &str = "Claude Code asks something in its terminal";
const TERMINAL_QUESTION_META: &str = "evomix/terminalQuestion";

/// The answer to one question that stands in the terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalAnswer {
    /// The person has chosen `stop`.
    Stop,
    /// The client has answered `cancelled`, or the question was withdrawn, for example by a `session/cancel`.
    Cancelled,
    /// The client cannot show the question, with the reason: an error, or a choice that was not offered.
    Unanswered(String),
}

/// Asks the client about questions that stand only in the terminal. Cloneable; works with and without a prompt in flight.
#[derive(Clone)]
pub struct TerminalQuestions {
    flow: Arc<FlowInner>,
    updates: UpdateSender,
}

impl std::fmt::Debug for TerminalQuestions {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TerminalQuestions")
            .finish_non_exhaustive()
    }
}

impl TerminalQuestions {
    pub(crate) fn new(flow: Arc<FlowInner>, updates: UpdateSender) -> Self {
        Self { flow, updates }
    }

    /// Sends everything that was passed on before, and then the request; fails, and sends nothing, on a closed session.
    ///
    /// Like a `flush`, it must not be awaited inside `create_session`; see [`crate::acp::SessionSpec::updates`].
    pub async fn ask(&self) -> Result<TerminalQuestion, DriverError> {
        // Subscribed before the flush, so a cancel that lands during it still withdraws the question.
        let withdrawal = self.flow.cancel_epoch.subscribe();
        self.check_open()?;
        self.updates.flush().await?;
        self.check_open()?;
        if self.flow.turn_cancelled.load(Ordering::SeqCst) {
            return Ok(TerminalQuestion {
                sent: None,
                settled: None,
            });
        }
        let call_id = token::random_call_id().map_err(|error| {
            DriverError::general(format!("the question could not get a call id: {error}"))
        })?;
        let request = terminal_request(&self.flow.config.session_id, call_id);
        let channel = self.flow.channel.clone();
        let handle = channel.send_permission_request(request);
        Ok(TerminalQuestion {
            sent: Some(SentQuestion {
                channel,
                request_id: handle.request_id,
                response: handle.response,
                withdrawal,
            }),
            settled: None,
        })
    }

    fn check_open(&self) -> Result<(), DriverError> {
        if self.flow.closed.load(Ordering::SeqCst) {
            return Err(DriverError::general(
                "the session is closed, so the question cannot be asked",
            ));
        }
        Ok(())
    }
}

/// One question that is open in the terminal. Dropping it withdraws it, unless the client has answered.
pub struct TerminalQuestion {
    /// `None` when the question was refused before it was sent, which answers `Cancelled`.
    sent: Option<SentQuestion>,
    settled: Option<TerminalAnswer>,
}

struct SentQuestion {
    channel: Arc<dyn PermissionChannel>,
    request_id: Value,
    response: BoxFuture<'static, Result<RequestPermissionResponse, AcpError>>,
    withdrawal: watch::Receiver<u64>,
}

impl TerminalQuestion {
    /// Waits for the answer. Cancel-safe, so it can sit in `tokio::select!` and be called again.
    pub async fn answer(&mut self) -> TerminalAnswer {
        if let Some(answer) = &self.settled {
            return answer.clone();
        }
        let Some(sent) = self.sent.as_mut() else {
            return TerminalAnswer::Cancelled;
        };
        let answer = tokio::select! {
            biased;
            result = sent.response.as_mut() => answer_of(result),
            _ = sent.withdrawal.changed() => match sent.take_ready() {
                // The client answered before the withdrawal reached it, so its answer counts.
                Some(result) => answer_of(result),
                None => {
                    sent.cancel(Why::Over);
                    TerminalAnswer::Cancelled
                }
            },
        };
        self.settled = Some(answer.clone());
        answer
    }

    /// Withdraws the question, which has gone from the terminal, unless the client has answered it.
    pub fn withdraw(mut self) {
        self.withdraw_unanswered(Why::Elsewhere);
    }

    fn withdraw_unanswered(&mut self, why: Why) {
        if self.settled.is_some() {
            return;
        }
        if let Some(mut sent) = self.sent.take()
            && sent.take_ready().is_none()
        {
            sent.cancel(why);
        }
    }
}

impl Drop for TerminalQuestion {
    fn drop(&mut self) {
        self.withdraw_unanswered(Why::Over);
    }
}

impl SentQuestion {
    /// The client's reply, when it is already here; nothing waits for it.
    fn take_ready(&mut self) -> Option<Result<RequestPermissionResponse, AcpError>> {
        match self
            .response
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(result) => Some(result),
            Poll::Pending => None,
        }
    }

    /// Asks the client to stop waiting; the channel does so at most once for the request.
    fn cancel(&self, why: Why) {
        self.channel.cancel_request(&self.request_id, why);
    }
}

/// Only `stop` is a choice; a cancelled request, or a cancel by the client, is `Cancelled`.
fn answer_of(result: Result<RequestPermissionResponse, AcpError>) -> TerminalAnswer {
    match result {
        Ok(response) => match response.outcome {
            RequestPermissionOutcome::Selected(selected)
                if selected.option_id.0.as_ref() == STOP_OPTION =>
            {
                TerminalAnswer::Stop
            }
            RequestPermissionOutcome::Selected(_) => TerminalAnswer::Unanswered(
                "the client answered with an option that was not offered".to_owned(),
            ),
            RequestPermissionOutcome::Cancelled => TerminalAnswer::Cancelled,
            _ => TerminalAnswer::Unanswered(
                "the client sent an outcome that this server does not know".to_owned(),
            ),
        },
        Err(error) if is_request_cancelled(&error) || is_lost_connection(&error) => {
            TerminalAnswer::Cancelled
        }
        Err(error) => TerminalAnswer::Unanswered(format!(
            "the client could not show the question: {}",
            error.message
        )),
    }
}

/// The SDK reports a lost connection with its own origin; an error that the client sent never has it.
fn is_lost_connection(error: &AcpError) -> bool {
    is_incoming_transport_closed(error) || is_connection_terminated(error)
}

/// Its own call with a fresh id and a title, one `stop` option, and a mark that tells clients what it is.
fn terminal_request(session_id: &SessionId, call_id: String) -> RequestPermissionRequest {
    let fields = ToolCallUpdateFields::new()
        .kind(Some(ToolKind::Other))
        .title(Some(QUESTION_TITLE.to_owned()));
    let stop = PermissionOption::new(
        PermissionOptionId::new(STOP_OPTION),
        "Stop",
        PermissionOptionKind::RejectOnce,
    );
    let mut meta = serde_json::Map::new();
    meta.insert(TERMINAL_QUESTION_META.to_owned(), json!(true));
    RequestPermissionRequest::new(
        session_id.clone(),
        ToolCallUpdate::new(call_id, fields),
        vec![stop],
    )
    .meta(meta)
}
