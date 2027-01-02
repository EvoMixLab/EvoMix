use agent_client_protocol::v1::schema::{RequestPermissionResponse, ToolCallUpdateFields};
use serde_json::json;
use tokio::sync::mpsc;

use super::*;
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

    fn cancel_request(&self, _request_id: &Value) {}
}

/// A turn can be cancelled and end while the disk still says where a link leads.
#[tokio::test]
async fn nobody_is_asked_for_a_turn_that_is_over() {
    let channel = Arc::new(Silent::default());
    let (updates, _received) = mpsc::channel(1);
    let updates = UpdateSender::from_channel(updates);
    let session = SessionId::new("s");
    let tools = ToolHandle::new(session.clone(), updates, Duration::ZERO);
    let flow = FlowInner::new(session, channel.clone(), tools, Duration::ZERO, None);
    let context = permission_context_of(&PermissionRequestHook {
        cwd: Some("/".to_owned()),
        tool_name: "Read".to_owned(),
        tool_input: json!({"file_path": "/notes"}),
        ..Default::default()
    });
    let call = ToolCallUpdate::new("call", ToolCallUpdateFields::new());
    let request = permission_request(&flow, &context, call);
    let guard = TicketGuard::new(&flow, Arc::new(SharedTicket::new()));
    let mut cancel_rx = flow.cancel_epoch.subscribe();
    let (_call, ended) = oneshot::channel();

    flow.cancel_all_pending();
    flow.end_turn();
    let outcome =
        run_standard_permission(&flow, &context, request, &mut cancel_rx, &guard, ended).await;

    assert!(!outcome.tool_allowed);
    assert_eq!(channel.0.load(Ordering::SeqCst), 0);
}
