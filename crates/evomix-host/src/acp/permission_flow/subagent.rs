//! A subagent's permission request. It stands for its own call: the request carries the subagent's tool use id, and
//! no `tool_call` is sent for it. It never moves a call of the main conversation.

use std::io;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use agent_client_protocol::v1::schema::{RequestPermissionRequest, ToolCallUpdate};
use serde_json::{Value, json};

use super::{
    CLOSED_DENY_MESSAGE, FORWARD_FAILURE_MESSAGE, FlowInner, SharedTicket, TicketGuard,
    permission_context_of, permission_request, run_standard_permission,
};
use crate::acp::hook_types::PermissionRequestHook;
use crate::acp::permissions::{
    CANCELLED_MESSAGE, PermissionContext, REJECT_AND_STOP, TicketOutcome, deny_decision,
    is_unsupported_ask_user, multi_question_deny_reply, permission_hook_reply,
};
use crate::acp::token;
use crate::acp::tool_format::tool_kind_and_title;

const UNNAMED_SUBAGENT_MESSAGE: &str =
    "The subagent that asked for this permission has no id or type";
const SUBAGENT_WAITS_FULL_MESSAGE: &str = "EvoMix denied this subagent action: too many subagent questions are open in this session. Answer them, then try again.";

/// Subagent hooks carry a non-null `agent_id`, which is the only origin this path takes.
pub(crate) fn is_subagent_request(hook: &PermissionRequestHook) -> bool {
    hook.extra.get("agent_id").is_some_and(|id| !id.is_null())
}

/// The subagent that asked, as its hook names it.
struct Subagent {
    id: String,
    kind: String,
}

impl Subagent {
    fn of(hook: &PermissionRequestHook) -> Option<Self> {
        let id = named_field(hook, "agent_id")?;
        let kind = named_field(hook, "agent_type")?;
        Some(Self { id, kind })
    }
}

fn named_field(hook: &PermissionRequestHook, key: &str) -> Option<String> {
    hook.extra
        .get(key)
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}

pub(crate) async fn run_subagent_permission(
    flow: Arc<FlowInner>,
    hook: PermissionRequestHook,
) -> Value {
    let shared = Arc::new(SharedTicket::new());
    let mut guard = TicketGuard::new(&flow, shared);
    if flow.closed.load(Ordering::SeqCst) {
        guard.finished = true;
        return permission_hook_reply(deny_decision(CLOSED_DENY_MESSAGE, false));
    }
    if is_unsupported_ask_user(&hook.tool_name, &hook.tool_input) {
        guard.finished = true;
        return multi_question_deny_reply();
    }
    let Some(subagent) = Subagent::of(&hook) else {
        tracing::warn!("denied a subagent permission request without its agent id or type");
        guard.finished = true;
        return permission_hook_reply(deny_decision(UNNAMED_SUBAGENT_MESSAGE, false));
    };
    // Subscribed before the pairing wait, so a turn cancel that lands during the wait is still seen.
    let mut cancel_rx = flow.cancel_epoch.subscribe();
    let tool_use_id = match subagent_call_id(&flow, &hook, &subagent).await {
        Ok(id) => id,
        Err(error) => {
            tracing::warn!(%error, "could not create an id for a subagent permission request");
            guard.finished = true;
            return permission_hook_reply(deny_decision(FORWARD_FAILURE_MESSAGE, false));
        }
    };
    let context = subagent_context_of(&hook);
    let Some(ended) = flow
        .tools
        .watch_subagent_call_end(&subagent.id, &tool_use_id)
    else {
        tracing::warn!(
            "denied a subagent permission request: the session has no room to follow its call"
        );
        guard.finished = true;
        return permission_hook_reply(deny_decision(SUBAGENT_WAITS_FULL_MESSAGE, false));
    };
    let request = subagent_request(&flow, &context, &hook, &subagent, tool_use_id);
    let outcome =
        run_standard_permission(&flow, &context, request, &mut cancel_rx, &guard, ended).await;
    let shared = guard.shared.clone();
    let reply = apply_subagent_outcome(&flow, &shared, outcome).await;
    guard.finished = true;
    reply
}

/// The subagent's own call when its `PreToolUse` was seen in time, else a fresh id that no `tool_call` uses.
async fn subagent_call_id(
    flow: &FlowInner,
    hook: &PermissionRequestHook,
    subagent: &Subagent,
) -> io::Result<String> {
    let paired = flow
        .tools
        .pair_subagent_call(&subagent.id, &hook.tool_name, &hook.tool_input)
        .await;
    match paired {
        Some(id) => Ok(id),
        None => token::random_call_id(),
    }
}

/// `reject-and-stop` is left out for a subagent: it would stop only the subagent, and the turn would go on.
fn subagent_context_of(hook: &PermissionRequestHook) -> PermissionContext {
    let mut context = permission_context_of(hook);
    context
        .options
        .retain(|option| option.option_id.0.as_ref() != REJECT_AND_STOP);
    context
}

/// Describes the subagent's call under its own tool use id, titled with the subagent's type; `_meta` names the subagent.
fn subagent_request(
    flow: &FlowInner,
    context: &PermissionContext,
    hook: &PermissionRequestHook,
    subagent: &Subagent,
    tool_use_id: String,
) -> RequestPermissionRequest {
    let (_, title) = tool_kind_and_title(&hook.tool_name, &hook.tool_input);
    let fields = flow
        .tools
        .permission_update_fields(&hook.tool_name, &hook.tool_input)
        .title(Some(format!("{}: {title}", subagent.kind)));
    let mut meta = serde_json::Map::new();
    meta.insert(
        "evomix/subagent".to_owned(),
        json!({"id": subagent.id, "type": subagent.kind}),
    );
    permission_request(flow, context, ToolCallUpdate::new(tool_use_id, fields)).meta(meta)
}

/// Only the hook reply is produced here: no session tool is marked in progress or completed for a subagent.
async fn apply_subagent_outcome(
    flow: &FlowInner,
    shared: &SharedTicket,
    outcome: TicketOutcome,
) -> Value {
    if outcome.cancel_acp_request {
        shared.cancel_outstanding(&*flow.channel);
    }
    outcome
        .http_body
        .unwrap_or_else(|| permission_hook_reply(deny_decision(CANCELLED_MESSAGE, false)))
}
