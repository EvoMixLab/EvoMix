use std::future::Future;
use std::time::Duration;

use tokio::sync::watch;

use crate::acp::driver::BoxFuture;
use crate::acp::tools::CallEnd;

pub(crate) enum RaceResult<R> {
    Response(R),
    Cancelled,
    Expired,
    /// The call that the question waits on has ended.
    Ended,
}

/// What ended the wait for a question's call to be shown to the client.
pub(crate) enum ShowResult<T> {
    Shown(T),
    Expired,
    /// A turn cancel or the session close, which deny the questions that still wait.
    Cancelled,
}

/// Runs `future` until the hook's own limit ends or a cancel wakes it, so a client that does not read cannot hold the hook.
pub(crate) async fn race_show<T>(
    expiry: Duration,
    future: impl Future<Output = T>,
    cancel_rx: &mut watch::Receiver<u64>,
) -> ShowResult<T> {
    let timer = expiry_future(expiry);
    tokio::pin!(future);
    tokio::pin!(timer);
    // A call that is already shown counts even when a cancel arrives at the same moment.
    tokio::select! {
        biased;
        result = &mut future => ShowResult::Shown(result),
        _ = cancel_rx.changed() => ShowResult::Cancelled,
        _ = &mut timer => ShowResult::Expired,
    }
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
    ended: &mut CallEnd,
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::sync::{oneshot, watch};

    use super::{RaceResult, ShowResult, race_request, race_show};
    use crate::acp::driver::BoxFuture;
    use crate::acp::tools::CallEnd;

    // The senders stay bound to the test, because dropping one ends the wait that it belongs to.
    #[tokio::test(start_paused = true)]
    async fn a_zero_expiry_never_expires() {
        let mut response: BoxFuture<'static, Result<(), agent_client_protocol::Error>> =
            Box::pin(std::future::pending());
        let (_cancel_sender, mut cancel_rx) = watch::channel(0_u64);
        let (_ended_sender, receiver) = oneshot::channel::<()>();
        let mut ended = CallEnd::watched(receiver);
        let race = race_request(Duration::ZERO, &mut response, &mut cancel_rx, &mut ended);
        let a_year = Duration::from_secs(365 * 24 * 60 * 60);
        assert!(
            tokio::time::timeout(a_year, race).await.is_err(),
            "a zero expiry must leave the question open"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_positive_expiry_expires_when_it_is_due() {
        let mut response: BoxFuture<'static, Result<(), agent_client_protocol::Error>> =
            Box::pin(std::future::pending());
        let (_cancel_sender, mut cancel_rx) = watch::channel(0_u64);
        let (_ended_sender, receiver) = oneshot::channel::<()>();
        let mut ended = CallEnd::watched(receiver);
        let race = race_request(
            Duration::from_secs(60),
            &mut response,
            &mut cancel_rx,
            &mut ended,
        );
        let outcome = tokio::time::timeout(Duration::from_secs(3600), race).await;
        assert!(matches!(outcome, Ok(RaceResult::Expired)));
    }

    // Without an expiry, only a cancel or close can end a question that the client never takes.
    #[tokio::test]
    async fn a_cancel_wakes_a_show_wait_that_has_no_expiry() {
        let (cancel_sender, mut cancel_rx) = watch::channel(0_u64);
        cancel_sender.send_replace(1);
        let showing = race_show(Duration::ZERO, std::future::pending::<()>(), &mut cancel_rx).await;
        assert!(matches!(showing, ShowResult::Cancelled));
    }

    #[tokio::test]
    async fn a_shown_call_counts_when_a_cancel_arrives_too() {
        let (cancel_sender, mut cancel_rx) = watch::channel(0_u64);
        cancel_sender.send_replace(1);
        let showing = race_show(Duration::ZERO, std::future::ready(7_u8), &mut cancel_rx).await;
        assert!(matches!(showing, ShowResult::Shown(7)));
    }

    #[tokio::test]
    async fn an_answer_counts_when_everything_else_is_ready_too() {
        for _ in 0..100 {
            let mut response: BoxFuture<'static, Result<(), agent_client_protocol::Error>> =
                Box::pin(std::future::ready(Ok(())));
            let (cancel_sender, mut cancel_rx) = watch::channel(0_u64);
            cancel_sender.send_replace(1);
            let (ended_sender, receiver) = oneshot::channel::<()>();
            drop(ended_sender);
            let mut ended = CallEnd::watched(receiver);
            let race = race_request(
                Duration::from_nanos(1),
                &mut response,
                &mut cancel_rx,
                &mut ended,
            );
            assert!(matches!(race.await, RaceResult::Response(Ok(()))));
        }
    }
}
