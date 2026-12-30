use std::sync::Arc;
use std::time::Duration;

use agent_client_protocol::v1::schema::CancelNotification;
use agent_client_protocol::v1::{ConnectionTo, Dispatch};
use agent_client_protocol::{Agent, Client, Result as AcpResult, UntypedMessage};
use tokio::io::{AsyncRead, AsyncWrite};

use crate::acp::capabilities::AGENT_NAME;
use crate::acp::driver::Driver;
use crate::acp::router_requests::{
    handle_initialize, handle_unknown_or_uninit, handle_unrecognized_method, route_session_method,
};
use crate::acp::session::ConnectionState;
use crate::acp::transport::budgeted_byte_streams;

#[derive(Debug, Clone)]
pub struct AcpServerConfig {
    pub approval_expiry: Duration,
    pub pairing_wait: Duration,
    pub cancel_fallback: Duration,
    /// Bounds updates waiting for the forwarder; the ACP SDK's writer queue behind it is unbounded.
    pub update_queue_capacity: usize,
    pub turn_end_grace: Duration,
    pub hook_queue_capacity: usize,
    pub session_ready_timeout: Duration,
}

impl Default for AcpServerConfig {
    fn default() -> Self {
        Self {
            approval_expiry: Duration::from_secs(1800),
            pairing_wait: Duration::from_millis(50),
            cancel_fallback: Duration::from_secs(3),
            update_queue_capacity: 1024,
            turn_end_grace: Duration::from_millis(200),
            hook_queue_capacity: 1024,
            session_ready_timeout: Duration::from_secs(10),
        }
    }
}

pub struct AcpServer {
    driver: Arc<dyn Driver>,
    config: AcpServerConfig,
}

impl AcpServer {
    pub fn new(driver: Arc<dyn Driver>, config: AcpServerConfig) -> Self {
        Self { driver, config }
    }

    pub fn with_driver(driver: Arc<dyn Driver>) -> Self {
        Self::new(driver, AcpServerConfig::default())
    }

    pub fn config(&self) -> &AcpServerConfig {
        &self.config
    }

    pub async fn serve<R, W>(self, incoming: R, outgoing: W) -> AcpResult<()>
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let state = Arc::new(ConnectionState::new(self.driver, self.config));
        let dispatch_state = state.clone();
        let eof_state = state.clone();
        let result = Agent
            .v1()
            .name(AGENT_NAME)
            .on_receive_dispatch(
                async move |dispatch: IncomingDispatch, cx: ConnectionTo<Client>| {
                    route_incoming(&dispatch_state, dispatch, cx).await
                },
                agent_client_protocol::on_receive_dispatch!(),
            )
            .connect_with(
                budgeted_byte_streams(incoming, outgoing, state.update_budget.clone()),
                async move |cx: ConnectionTo<Client>| {
                    eof_state.ensure_connection(&cx);
                    cx.incoming_closed().await;
                    eof_state.shutdown_async().await;
                    Ok(())
                },
            )
            .await;
        state.shutdown_sync();
        result
    }

    pub async fn serve_stdio(self) -> AcpResult<()> {
        self.serve(tokio::io::stdin(), tokio::io::stdout()).await
    }
}

type IncomingDispatch = Dispatch<UntypedMessage, UntypedMessage>;

async fn route_incoming(
    state: &Arc<ConnectionState>,
    dispatch: IncomingDispatch,
    cx: ConnectionTo<Client>,
) -> AcpResult<agent_client_protocol::Handled<IncomingDispatch>> {
    state.ensure_connection(&cx);
    match dispatch {
        Dispatch::Response(result, router) => {
            if let Err(error) = router.route_with_result(result) {
                tracing::warn!(%error, "response could not be routed to its request");
            }
        }
        Dispatch::Notification(notification) => {
            if notification.method() == "session/cancel" {
                match serde_json::from_value::<CancelNotification>(notification.params().clone()) {
                    Ok(cancel) => state.cancel_session(&cancel.session_id.0),
                    Err(error) => tracing::warn!(
                        category = ?error.classify(),
                        "session/cancel without a valid sessionId was ignored"
                    ),
                }
            } else if notification.method() == "$/cancel_request" {
                cancel_client_request(state, notification.params());
            }
        }
        Dispatch::Request(message, responder) => {
            route_request(state, &cx, message.method(), message.params(), responder);
        }
    }
    // Never pass notifications or requests to default handlers (no retry parking, no echo).
    Ok(agent_client_protocol::Handled::Yes)
}

/// A requestId can also name the client's own prompt, so a waiting permission under the same id is denied, which is the safe outcome.
fn cancel_client_request(state: &ConnectionState, params: &serde_json::Value) {
    let Some(request_id) = params.get("requestId") else {
        tracing::warn!("$/cancel_request without a requestId was ignored");
        return;
    };
    if !state.client_cancels.cancel(request_id) {
        tracing::debug!("$/cancel_request matched no waiting permission request");
    }
}

fn route_request(
    state: &Arc<ConnectionState>,
    cx: &ConnectionTo<Client>,
    method: &str,
    params: &serde_json::Value,
    responder: agent_client_protocol::v1::Responder<serde_json::Value>,
) {
    if method == "initialize" {
        return handle_initialize(state, params, responder);
    }
    if !state.initialized.load(std::sync::atomic::Ordering::SeqCst)
        || state.closed.load(std::sync::atomic::Ordering::SeqCst)
    {
        return handle_unknown_or_uninit(state, responder);
    }
    if let Some(unhandled) = route_session_method(state, cx, method, params, responder) {
        handle_unrecognized_method(unhandled);
    }
}
