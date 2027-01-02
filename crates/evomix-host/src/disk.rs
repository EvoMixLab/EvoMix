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
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use evomix_protocol::{About, Action, Approval, FileEdit};

use crate::attachments::disks::Disks;
use crate::{Event, Step};
use lead::Session;

/// What the disk has said about the requests of a step, by the identifier of each request. A request
/// without an entry was not looked at.
pub type Checked = HashMap<String, Result<Action, Refusal>>;

/// Why the disk gives no changes for a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The changes together are more than a request may hold, once they are stored with it.
    TooBig,
    /// Any other reason. It completes "…, and {reason}."
    Reason(String),
}

impl From<String> for Refusal {
    fn from(reason: String) -> Self {
        Self::Reason(reason)
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooBig => f.write_str("the changes are too big to show"),
            Self::Reason(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for Refusal {}

/// How long the disk may take to answer about the requests of one batch of lines.
const LIMIT: Duration = Duration::from_secs(2);

/// Why the disk gave no answer in time. It completes "…, and {reason}."
const TIMED_OUT: &str = "your disk did not answer EvoMix in time";
/// Why a request that did not come from a line was not looked at.
pub const UNCHECKED: &str = "EvoMix did not look at your disk for it";

/// When the disk must have answered about the requests of one batch of lines. The batch has [`LIMIT`]
/// in all, however many requests it has.
pub fn batch_deadline() -> tokio::time::Instant {
    tokio::time::Instant::now() + LIMIT
}

/// Looks at the disk for the folder of one run. The threads that wait for a disk are shared by the
/// runs of the host, and apart from the threads of the attachments, so that a disk which does not
/// answer never takes the threads that the attachments need.
#[derive(Debug, Clone)]
pub struct Disk {
    folder: PathBuf,
    disks: Disks,
}

impl Disk {
    pub fn new(folder: PathBuf, disks: Disks) -> Self {
        Self { folder, disks }
    }

    /// Looks at the requests of the step that need the disk, one after the other. All of them share
    /// `deadline`. A request that finds it passed is not looked at, and gets the reason why it has no
    /// answer.
    pub async fn check(&self, step: &Step, deadline: tokio::time::Instant) -> Checked {
        let mut checked = Checked::new();
        for (id, edits) in wanted(step) {
            let folder = self.folder.clone();
            let answer = match self
                .disks
                .ask(deadline, move || inspect(&folder, edits))
                .await
            {
                Some(answer) => answer.map(Action::Files),
                None => Err(Refusal::Reason(TIMED_OUT.to_owned())),
            };
            checked.insert(id, answer);
        }
        checked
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

fn inspect(folder: &Path, edits: Vec<FileEdit>) -> Result<Vec<FileEdit>, Refusal> {
    Session::new(folder)?.files(edits)
}
