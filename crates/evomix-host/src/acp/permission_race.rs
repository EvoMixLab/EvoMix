use std::time::Duration;

use tokio::sync::watch;

use crate::acp::driver::BoxFuture;

pub(crate) enum RaceResult<R> {
    Response(R),
    Cancelled,
    Expired,
}

fn expiry_future(expiry: Duration) -> BoxFuture<'static, ()> {
    if expiry.is_zero() {
        Box::pin(std::future::pending::<()>())
    } else {
        Box::pin(tokio::time::sleep(expiry))
    }
}

pub(crate) async fn race_request<T>(
    expiry: Duration,
    response: &mut BoxFuture<'static, Result<T, agent_client_protocol::Error>>,
    cancel_rx: &mut watch::Receiver<u64>,
) -> RaceResult<Result<T, agent_client_protocol::Error>> {
    let timer = expiry_future(expiry);
    tokio::pin!(timer);
    tokio::select! {
        result = response.as_mut() => RaceResult::Response(result),
        _ = cancel_rx.changed() => RaceResult::Cancelled,
        _ = &mut timer => RaceResult::Expired,
    }
}
