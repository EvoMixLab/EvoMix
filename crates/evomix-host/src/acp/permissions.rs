use agent_client_protocol::Error as AcpError;
use agent_client_protocol::v1::schema::{
    PermissionOption, RequestPermissionRequest, RequestPermissionResponse,
};
use evomix_protocol::Why;
use serde_json::{Value, json};

use crate::acp::driver::BoxFuture;

pub use crate::acp::permission_decisions::{
    allow_decision, decision_for_option, decision_from_response, deny_decision,
    extract_refusal_reason, is_unsupported_ask_user, multi_question_deny_reply,
    permission_hook_reply,
};
pub use crate::acp::permission_options::permission_options;

pub const ALLOW_ONCE: &str = "allow-once";
/// The rules that Claude Code suggests.
pub const ALLOW_SESSION: &str = "allow-session";
/// All changes to files in the folders of the session.
pub const ALLOW_EDITS: &str = "allow-edits";
/// One more folder for the session.
pub const ALLOW_FOLDER: &str = "allow-folder";
pub const REJECT_ONCE: &str = "reject-once";
pub const REJECT_WITH_REASON: &str = "reject-with-reason";
pub const REJECT_AND_STOP: &str = "reject-and-stop";
pub const CHOICE_PREFIX: &str = "choice:";

pub const REASON_META_KEY: &str = "evomix/reason";
/// In an answer: more options of the kind `allow_always` that count besides the selected one.
pub const ALSO_ALLOW_META_KEY: &str = "evomix/alsoAllow";
/// What Claude Code gets for an option of the kind `allow_always`.
pub const SUGGESTION_META_KEY: &str = "evomix/suggestion";
/// In `$/cancel_request`: why nobody waits for the answer any more.
pub const WHY_META_KEY: &str = "evomix/why";
pub const DEFAULT_DENY_MESSAGE: &str = "The user declined this tool use.";
pub const CANCELLED_MESSAGE: &str = "Cancelled by user";
pub const INVALID_OPTION_MESSAGE: &str = "Invalid permission option";
pub const INVALID_OUTCOME_MESSAGE: &str = "Invalid permission outcome";
pub const INVALID_REQUEST_MESSAGE: &str = "Invalid permission request";
pub const EXPIRED_MESSAGE: &str = "Permission request expired before the user answered.";
pub const PERMISSION_UNREADABLE_MESSAGE: &str = "EvoMix denied this action: the permission request could not be read in full (it is over 32 MiB, or the connection was interrupted).";
pub const MULTI_QUESTION_GUIDANCE: &str = "This question needs multiple answers or selections that this dialog cannot collect. Please state your choices in plain text in your next message.";

/// In-flight permission (or form elicitation) request sent to the ACP client.
pub struct PermissionRequestHandle<T> {
    pub request_id: Value,
    pub response: BoxFuture<'static, Result<T, AcpError>>,
}

/// Connection-level operations needed by the permission state machine.
pub trait PermissionChannel: Send + Sync {
    fn send_permission_request(
        &self,
        request: RequestPermissionRequest,
    ) -> PermissionRequestHandle<RequestPermissionResponse>;
    /// Sends `elicitation/create` with these parameters. They are raw, so that a form of somebody else keeps
    /// the order of its fields.
    fn send_form(&self, params: Value) -> PermissionRequestHandle<Value>;
    fn cancel_request(&self, request_id: &Value, why: Why);
}

/// Static tool data for one permission decision, keeping function parameter counts small.
#[derive(Debug, Clone)]
pub struct PermissionContext {
    /// The folder in which Claude Code works at the moment.
    pub cwd: Option<String>,
    /// What Claude Code says about the server of an MCP tool.
    pub mcp_server: Option<Value>,
    pub tool_name: String,
    pub tool_input: Value,
    pub options: Vec<PermissionOption>,
}

impl PermissionContext {
    /// What ACP has no field for.
    pub fn meta(&self) -> serde_json::Map<String, Value> {
        let mut meta = serde_json::Map::new();
        meta.insert("evomix/tool".to_owned(), json!(self.tool_name));
        if let Some(cwd) = &self.cwd {
            meta.insert("evomix/cwd".to_owned(), json!(cwd));
        }
        if let Some(server) = &self.mcp_server {
            meta.insert("evomix/mcpServer".to_owned(), server.clone());
        }
        meta
    }

    pub fn has_option(&self, option_id: &str) -> bool {
        self.option(option_id).is_some()
    }

    /// What Claude Code gets for this option, if it counts until the session ends.
    pub fn lasting_updates(&self, option_id: &str) -> Option<&Vec<Value>> {
        let meta = self.option(option_id)?.meta.as_ref()?;
        meta.get(SUGGESTION_META_KEY)?.as_array()
    }

    fn option(&self, option_id: &str) -> Option<&PermissionOption> {
        let mut options = self.options.iter();
        options.find(|option| option.option_id.0.as_ref() == option_id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TicketState {
    Pending,
    Answered,
    Expired,
    Cancelled,
    Withdrawn,
}

/// Effects produced by the winning transition of a permission ticket (at most once).
#[derive(Debug)]
pub struct TicketOutcome {
    pub http_body: Option<Value>,
    /// Why the client gets a cancel. `None` if it has answered.
    pub withdraws: Option<Why>,
    pub tool_allowed: bool,
    pub tool_message: String,
    /// The call ended while its question waited, so its status is final and nothing is written to it.
    pub call_ended: bool,
    /// The refusal stops Claude Code.
    pub ends_turn: bool,
}

/// The empty reply that Claude Code takes as no decision, for a question whose call has ended.
pub fn withdrawn_reply() -> Value {
    json!({})
}

/// State machine for one permission hook request. Ignores every transition after the first.
#[derive(Debug)]
pub struct PermissionTicket {
    state: TicketState,
}

impl Default for PermissionTicket {
    fn default() -> Self {
        Self::new()
    }
}

impl PermissionTicket {
    pub fn new() -> Self {
        Self {
            state: TicketState::Pending,
        }
    }

    pub fn state(&self) -> TicketState {
        self.state
    }

    fn transition(&mut self, next: TicketState, outcome: TicketOutcome) -> Option<TicketOutcome> {
        if self.state != TicketState::Pending {
            tracing::debug!("late or duplicate permission outcome ignored");
            return None;
        }
        self.state = next;
        Some(outcome)
    }

    fn settle_decision(
        &mut self,
        next: TicketState,
        decision: Value,
        withdraws: Option<Why>,
    ) -> Option<TicketOutcome> {
        let tool_allowed = decision.get("behavior").and_then(Value::as_str) == Some("allow");
        let tool_message = if tool_allowed {
            String::new()
        } else {
            decision
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or(DEFAULT_DENY_MESSAGE)
                .to_owned()
        };
        let ends_turn = decision["interrupt"] == json!(true);
        let http_body = Some(permission_hook_reply(decision));
        self.transition(
            next,
            TicketOutcome {
                http_body,
                withdraws,
                tool_allowed,
                tool_message,
                call_ended: false,
                ends_turn,
            },
        )
    }

    pub fn settle_response(
        &mut self,
        result: &Result<RequestPermissionResponse, AcpError>,
        context: &PermissionContext,
    ) -> Option<TicketOutcome> {
        let decision = match result {
            Ok(response) => decision_from_response(response, context),
            Err(error) => deny_decision(message_for(error), false),
        };
        self.answer(decision)
    }

    /// The client has answered, and this is what Claude Code gets for it.
    pub fn answer(&mut self, decision: Value) -> Option<TicketOutcome> {
        self.settle_decision(TicketState::Answered, decision, None)
    }

    pub fn expire(&mut self) -> Option<TicketOutcome> {
        let decision = deny_decision(EXPIRED_MESSAGE, false);
        self.settle_decision(TicketState::Expired, decision, Some(Why::Expired))
    }

    /// The call of the question ended first: the hook gets an empty reply and the question is cancelled at the client.
    pub fn withdraw(&mut self, why: Why) -> Option<TicketOutcome> {
        self.transition(
            TicketState::Withdrawn,
            TicketOutcome {
                http_body: Some(withdrawn_reply()),
                withdraws: Some(why),
                tool_allowed: false,
                tool_message: String::new(),
                call_ended: true,
                ends_turn: false,
            },
        )
    }

    pub fn cancel(&mut self) -> Option<TicketOutcome> {
        let decision = deny_decision(CANCELLED_MESSAGE, false);
        self.settle_decision(TicketState::Cancelled, decision, Some(Why::Over))
    }
}

/// What Claude Code reads if the client has answered with an error.
pub(crate) fn message_for(error: &AcpError) -> &'static str {
    if is_request_cancelled(error) {
        return CANCELLED_MESSAGE;
    }
    tracing::warn!(code = %error.code, message = %error.message, "client failed a request");
    INVALID_OUTCOME_MESSAGE
}

pub(crate) fn is_request_cancelled(error: &AcpError) -> bool {
    error.code.value() == -32800
}
