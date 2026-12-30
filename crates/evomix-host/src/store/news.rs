use std::collections::HashMap;

use tokio::sync::watch;

use super::StoreError;
use crate::SessionId;

/// Tells waiting readers of the last write to each session since the database was opened: the number
/// of its last event, or why nothing was stored. Clones share it.
#[derive(Debug, Clone, Default)]
pub(super) struct News(watch::Sender<HashMap<SessionId, Result<u64, StoreError>>>);

impl News {
    pub fn add(&self, session: &SessionId, write: Result<u64, StoreError>) {
        self.0.send_modify(|writes| {
            writes.insert(session.clone(), write);
        });
    }

    /// Waits until an event with a higher number than this is stored, or until a write has failed.
    pub async fn after(&self, session: &SessionId, number: u64) -> Result<(), StoreError> {
        let is_news = |write: &Result<u64, _>| !matches!(write, Ok(last) if *last <= number);
        let mut writes = self.0.subscribe();
        let news = writes
            .wait_for(|writes| writes.get(session).is_some_and(is_news))
            .await;
        // Waiting cannot fail, because this list can still send.
        let write = news.ok().and_then(|writes| writes.get(session).cloned());
        write.map_or(Ok(()), |write| write.map(drop))
    }
}
