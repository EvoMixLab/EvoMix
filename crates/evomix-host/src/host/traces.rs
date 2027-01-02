use super::Host;
use crate::attachments::Attachments;
use crate::{Store, TracesError};

/// How many bytes stay free on the disk when the database file is written anew.
pub(super) const SPARE: u64 = 1_000_000_000;

impl Host {
    /// Why the last start could not remove the last traces of deleted sessions.
    pub fn traces(&self) -> Option<&TracesError> {
        self.traces.as_deref()
    }
}

/// Finishes what was not finished when sessions were deleted, and then removes what is left of them in
/// the gaps of the database file. No agent may run yet, because nothing can be saved meanwhile.
pub(super) async fn remove_traces(
    store: &Store,
    attachments: &Attachments,
    spare: u64,
) -> Result<(), TracesError> {
    if !store.has_traces().await? {
        return Ok(());
    }
    // What fails here keeps its record. The app asks for the same again right after the start, and
    // that call returns what has failed.
    attachments.clean().await;
    store.write_anew(spare).await
}
