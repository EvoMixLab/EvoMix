//! Which file an agent gets for each attachment, and whether that is still there.

#[cfg(test)]
mod tests;

use std::env::temp_dir;
use std::fs::{self, Metadata};
use std::io;
use std::panic::resume_unwind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use evomix_protocol::{Attachment, AttachmentKind};
use tokio::fs::canonicalize;
use tokio::task::spawn_blocking;
use tokio::time::{Instant, timeout_at};

use super::path::arrives;
use super::take::{closed, modified};
use super::{AttachError, Unsendable};
use crate::Part;

/// How long a message waits for the disks of its files.
const PATIENCE: Duration = Duration::from_secs(2);

type Look = fn(&Path) -> io::Result<Metadata>;

/// Where the files of attachments are. Clones share it.
#[derive(Clone)]
pub(crate) struct Files {
    /// The folder with the copies.
    copies: Arc<Path>,
    /// Folders in which the system removes files at any time.
    temporary: Arc<[PathBuf]>,
    look: Look,
}

impl Files {
    /// With the folders for temporary files of this computer.
    pub async fn open(copies: Arc<Path>) -> Self {
        let mut temporary = Vec::new();
        for folder in [
            temp_dir(),
            "/tmp".into(),
            "/var/tmp".into(),
            "/var/folders".into(),
        ] {
            // The path of an attachment has no symbolic links, and not every system has all of these.
            temporary.extend(canonicalize(folder).await);
        }
        Self::new(copies, temporary.into())
    }

    pub fn new(copies: Arc<Path>, temporary: Arc<[PathBuf]>) -> Self {
        Self {
            copies,
            temporary,
            look: |path| fs::metadata(path),
        }
    }

    /// The most characters that this one adds to a text, whichever file the agent gets.
    pub fn characters(&self, attachment: &Attachment) -> usize {
        let length = |path: Option<&str>| path.map_or(0, |path| path.chars().count() + 1);
        let own = length(attachment.path.as_deref());
        let copy = length(self.copy(attachment).as_deref());
        // The one is for the slash of a folder.
        1 + if is_converted(attachment) {
            own + copy
        } else {
            own.max(copy)
        }
    }

    /// Fails with the first one that is not there any more. For a picture, its copy is enough.
    pub async fn are_there(&self, attachments: &[Attachment]) -> Result<(), Unsendable> {
        let deadline = Instant::now() + PATIENCE;
        for attachment in attachments {
            let path = self.copy(attachment).or_else(|| attachment.path.clone());
            let (path, look) = (path.unwrap_or_default(), self.look);
            let about = in_time(deadline, move || look(Path::new(&path))).await;
            let reason = match about {
                Some(Ok(about)) if is_the_same_kind(&about, attachment) => continue,
                Some(Ok(_)) => AttachError::Missing,
                Some(Err(error)) => closed(error),
                None => AttachError::Slow,
            };
            let id = attachment.id.clone();
            return Err(Unsendable::One { id, reason });
        }
        Ok(())
    }

    /// What an agent gets for each of these messages now: first the pictures, and then the files.
    pub async fn choose(self, messages: Vec<Vec<Attachment>>) -> Vec<Vec<Part>> {
        let messages = Arc::new(messages);
        let (files, asked) = (self.clone(), messages.clone());
        let looked = move || files.parts_of(&asked, Some(files.look));
        let parts = in_time(Instant::now() + PATIENCE, looked).await;
        parts.unwrap_or_else(|| self.parts_of(&messages, None))
    }

    /// Without a look at the disk, nobody knows whether the person's own pictures are still the same.
    fn parts_of(&self, messages: &[Vec<Attachment>], look: Option<Look>) -> Vec<Vec<Part>> {
        let parts = |attachments: &Vec<Attachment>| self.parts(attachments, look);
        messages.iter().map(parts).collect()
    }

    fn parts(&self, attachments: &[Attachment], look: Option<Look>) -> Vec<Part> {
        let (mut pictures, mut files) = (Vec::new(), Vec::new());
        for attachment in attachments {
            let (own, copy) = (attachment.path.clone(), self.copy(attachment));
            match attachment.kind {
                AttachmentKind::Picture if is_converted(attachment) => {
                    pictures.extend(copy);
                    // The agent sees the copy, and can work on the original.
                    let is_there = |path: &String| {
                        look.is_none_or(|look| look(path.as_ref()).is_ok_and(|it| it.is_file()))
                    };
                    files.extend(own.filter(is_there));
                }
                AttachmentKind::Picture => {
                    let own = own.filter(|path| {
                        look.is_some_and(|look| self.is_usable(attachment, path.as_ref(), look))
                    });
                    pictures.extend(own.or(copy));
                }
                AttachmentKind::File => files.extend(own.or(copy)),
                AttachmentKind::Folder => files.extend(own.map(|path| format!("{path}/"))),
            }
        }
        let pictures = pictures.into_iter().map(Part::Picture);
        pictures.chain(files.into_iter().map(Part::File)).collect()
    }

    /// Whether the person's own picture is still the one that was added, and every agent takes it.
    fn is_usable(&self, picture: &Attachment, path: &Path, look: Look) -> bool {
        let ending = path.extension().unwrap_or_default();
        let is_known = ["png", "jpg", "jpeg", "gif", "webp"]
            .iter()
            .any(|known| ending.eq_ignore_ascii_case(known));
        let is_same = |about: Metadata| {
            about.is_file()
                && Some(about.len()) == picture.size
                && modified(&about) == picture.modified
        };
        is_known
            && path.to_str().is_some_and(arrives)
            && !self.temporary.iter().any(|folder| path.starts_with(folder))
            && look(path).is_ok_and(is_same)
    }

    /// The path of the copy, if EvoMix has one.
    fn copy(&self, attachment: &Attachment) -> Option<String> {
        let copy = attachment.copy.as_ref()?;
        let path = self.copies.join(&attachment.id).join(&copy.file);
        // The app keeps its data in a folder of macOS, where every path is valid UTF-8.
        Some(path.to_string_lossy().into_owned())
    }
}

/// Whether the copy has another format than the person's own picture.
fn is_converted(attachment: &Attachment) -> bool {
    attachment.copy.as_ref().is_some_and(|copy| copy.converted)
}

fn is_the_same_kind(about: &Metadata, attachment: &Attachment) -> bool {
    match attachment.kind {
        AttachmentKind::Folder => about.is_dir(),
        AttachmentKind::File | AttachmentKind::Picture => about.is_file(),
    }
}

/// Does work that looks at files. None if their disk does not answer in time. The work then keeps its
/// thread.
async fn in_time<T: Send + 'static>(
    deadline: Instant,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let finished = timeout_at(deadline, spawn_blocking(work)).await.ok()?;
    match finished.map_err(tokio::task::JoinError::try_into_panic) {
        Ok(result) => Some(result),
        Err(Ok(panic)) => resume_unwind(panic),
        // Only the end of the program gives such work up.
        Err(Err(_)) => None,
    }
}
