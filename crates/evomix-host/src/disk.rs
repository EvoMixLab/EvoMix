//! What the host looks up on the disk before it stores a request to change files: where each path
//! really leads, whether that is outside the folder of the session, and how a change compares with
//! the file that it would change.

mod compare;
mod diff;
mod edits;
mod lead;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;

use evomix_protocol::{About, Action, Approval, FileEdit};
use tokio::task::JoinError;

use crate::{Event, Step};
use lead::Session;

/// What the disk has said about the requests of a step, by the identifier of each request. A request
/// without an entry was not looked at.
pub type Checked = HashMap<String, Result<Action, String>>;

/// How long the disk may take to answer about the requests of one step.
const LIMIT: Duration = Duration::from_secs(2);

/// Why the disk gave no answer in time. It completes "…, and {reason}."
const TIMED_OUT: &str = "your disk did not answer EvoMix in time";
/// Why a request that did not come from a line was not looked at.
pub const UNCHECKED: &str = "EvoMix did not look at your disk for it";
/// Why the look at the disk failed.
const FAILED: &str = "EvoMix could not look at your disk";

/// Looks at the disk for the folder of one session.
#[derive(Debug, Clone)]
pub struct Disk {
    folder: PathBuf,
}

impl Disk {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    /// Looks at the requests of the step that need the disk. The answers come within [`LIMIT`], or
    /// each request gets the reason why it has none.
    pub async fn check(&self, step: &Step) -> Checked {
        let requests = wanted(step);
        if requests.is_empty() {
            return Checked::new();
        }
        let ids: Vec<String> = requests.iter().map(|(id, _)| id.clone()).collect();
        let folder = self.folder.clone();
        let work = tokio::task::spawn_blocking(move || look(&folder, requests));
        within(LIMIT, ids, work).await
    }
}

/// The answers of the work, or the reason for each request when the work fails or takes too long.
async fn within<F>(limit: Duration, ids: Vec<String>, work: F) -> Checked
where
    F: Future<Output = Result<Checked, JoinError>>,
{
    match tokio::time::timeout(limit, work).await {
        Ok(Ok(answers)) => answers,
        Ok(Err(_)) => missing(ids, FAILED),
        Err(_) => missing(ids, TIMED_OUT),
    }
}

/// The requests to change files in the step, with their edits.
fn wanted(step: &Step) -> Vec<(String, Vec<FileEdit>)> {
    step.events
        .iter()
        .filter_map(|event| match event {
            Event::Asked { id, request } => match &request.about {
                About::Approval(Approval {
                    action: Action::Files(edits),
                    ..
                }) => Some((id.clone(), edits.clone())),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn look(folder: &Path, requests: Vec<(String, Vec<FileEdit>)>) -> Checked {
    requests
        .into_iter()
        .map(|(id, edits)| (id, inspect(folder, edits).map(Action::Files)))
        .collect()
}

fn inspect(folder: &Path, edits: Vec<FileEdit>) -> Result<Vec<FileEdit>, String> {
    Session::new(folder)?.files(edits)
}

fn missing(ids: Vec<String>, reason: &str) -> Checked {
    ids.into_iter()
        .map(|id| (id, Err(reason.to_owned())))
        .collect()
}
