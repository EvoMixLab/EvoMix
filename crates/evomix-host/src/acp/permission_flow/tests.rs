use std::time::Duration;

use agent_client_protocol::v1::schema::{
    RequestPermissionResponse, SessionId, ToolCallUpdateFields,
};
use serde_json::json;
use tokio::sync::mpsc;

use super::*;
use crate::acp::capabilities::ClientForms;
use crate::acp::outgoing::UpdateSender;
use crate::acp::permissions::PermissionRequestHandle;

/// Counts the questions and answers none of them.
#[derive(Default)]
struct Silent(AtomicUsize);

impl PermissionChannel for Silent {
    fn send_permission_request(
        &self,
        _request: RequestPermissionRequest,
    ) -> PermissionRequestHandle<RequestPermissionResponse> {
        self.0.fetch_add(1, Ordering::SeqCst);
        PermissionRequestHandle {
            request_id: json!(1),
            response: Box::pin(std::future::pending()),
        }
    }

    fn send_form(&self, _params: Value) -> PermissionRequestHandle<Value> {
        self.0.fetch_add(1, Ordering::SeqCst);
        PermissionRequestHandle {
            request_id: json!(1),
            response: Box::pin(std::future::pending()),
        }
    }

    fn cancel_request(&self, _request_id: &Value, _why: Why) {}
}

/// How often the client is asked for a turn that was cancelled, and has ended, before the request could go out.
async fn asked_too_late(tool_name: &str, tool_input: Value) -> usize {
    let channel = Arc::new(Silent::default());
    let (updates, _received) = mpsc::channel(1);
    let updates = UpdateSender::from_channel(updates);
    let session = SessionId::new("s");
    let tools = ToolHandle::new(session.clone(), updates, Duration::ZERO);
    let forms = ClientForms {
        fields: true,
        pages: true,
    };
    let config = HookReceiverConfig {
        session_id: session,
        forms,
        ..Default::default()
    };
    let flow = FlowInner::new(config, channel.clone(), tools);
    let context = permission_context_of(&PermissionRequestHook {
        cwd: Some("/".to_owned()),
        tool_name: tool_name.to_owned(),
        tool_input,
        ..Default::default()
    });
    let call = ToolCallUpdate::new("call", ToolCallUpdateFields::new());
    let request = permission_request(&flow, &context, call);
    let guard = TicketGuard::new(&flow, Arc::new(SharedTicket::new()));
    let mut cancel_rx = flow.cancel_epoch.subscribe();
    let (_call, ended) = oneshot::channel();
    let wait = Wait {
        cancel_rx: &mut cancel_rx,
        guard: &guard,
        ended,
    };

    flow.cancel_all_pending();
    flow.end_turn();
    let outcome = run_standard_permission(&flow, &context, request, wait).await;

    assert!(!outcome.tool_allowed);
    channel.0.load(Ordering::SeqCst)
}

/// A turn can be cancelled and end while the disk still says where a link leads.
#[tokio::test]
async fn nobody_is_asked_for_a_turn_that_is_over() {
    let read = json!({"file_path": "/notes"});
    assert_eq!(asked_too_late("Read", read).await, 0);
    let question = json!({"question": "Which?", "options": [{"label": "A"}]});
    let questions = json!({ "questions": [question] });
    assert_eq!(asked_too_late("AskUserQuestion", questions).await, 0);
}
