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
use std::path::{Path, PathBuf};
use std::time::Duration;

use evomix_protocol::{About, Action, Approval, FileEdit};

use crate::attachments::disks::Disks;
use crate::{Event, Step};
use lead::Session;

/// What the disk has said about the requests of a step, by the identifier of each request. A request
/// without an entry was not looked at.
pub type Checked = HashMap<String, Result<Action, String>>;

/// How long the disk may take to answer about one request.
const LIMIT: Duration = Duration::from_secs(2);

/// Why the disk gave no answer in time. It completes "…, and {reason}."
const TIMED_OUT: &str = "your disk did not answer EvoMix in time";
/// Why a request that did not come from a line was not looked at.
pub const UNCHECKED: &str = "EvoMix did not look at your disk for it";

/// Looks at the disk for the folder of one session. The threads that wait for a disk are this
/// session's own, so a disk that does not answer never takes the threads of the attachments.
#[derive(Debug, Clone)]
pub struct Disk {
    folder: PathBuf,
    disks: Disks,
}

impl Disk {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            disks: Disks::new(),
        }
    }

    /// Looks at the requests of the step that need the disk, one after the other. Each request has
    /// [`LIMIT`] from the moment it is asked, or it gets the reason why it has no answer.
    pub async fn check(&self, step: &Step) -> Checked {
        let mut checked = Checked::new();
        for (id, edits) in wanted(step) {
            let folder = self.folder.clone();
            let deadline = tokio::time::Instant::now() + LIMIT;
            let answer = match self
                .disks
                .ask(deadline, move || inspect(&folder, edits))
                .await
            {
                Some(answer) => answer.map(Action::Files),
                None => Err(TIMED_OUT.to_owned()),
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

fn inspect(folder: &Path, edits: Vec<FileEdit>) -> Result<Vec<FileEdit>, String> {
    Session::new(folder)?.files(edits)
}
