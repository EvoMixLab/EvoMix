use std::time::Duration;

use tokio::sync::{oneshot, watch};

use crate::acp::driver::BoxFuture;

pub(crate) enum RaceResult<R> {
    Response(R),
    Cancelled,
    Expired,
    /// The call that the question waits on has ended.
    Ended,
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
    ended: &mut oneshot::Receiver<()>,
) -> RaceResult<Result<T, agent_client_protocol::Error>> {
    let timer = expiry_future(expiry);
    tokio::pin!(timer);
    // The client's answer is checked first, so when several things are ready at once the answer counts.
    tokio::select! {
        biased;
        result = response.as_mut() => RaceResult::Response(result),
        _ = cancel_rx.changed() => RaceResult::Cancelled,
        _ = &mut *ended => RaceResult::Ended,
        _ = &mut timer => RaceResult::Expired,
    }
}
