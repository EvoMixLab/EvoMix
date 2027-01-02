//! Which file an agent gets for each attachment, and whether that is still there.

#[cfg(test)]
mod tests;

use std::env::temp_dir;
use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use evomix_protocol::{Attachment, AttachmentKind};
use tokio::time::Instant;

use super::disks::{Disks, LATE};
use super::path::arrives;
use super::take::{closed, modified};
use super::{AttachError, Unsendable};
use crate::acp::prompt_rules::plain_or_address;
use crate::{Part, StoreError};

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
    disks: Disks,
    look: Look,
}

impl Files {
    /// With the folders for temporary files of this computer. Each one is read by the deadline, and one
    /// that does not answer stops the open, as the records do.
    pub(super) async fn open(
        copies: Arc<Path>,
        disks: Disks,
        deadline: Instant,
    ) -> Result<Self, StoreError> {
        let mut temporary = Vec::new();
        for folder in [
            temp_dir(),
            "/tmp".into(),
            "/var/tmp".into(),
            "/var/folders".into(),
        ] {
            let path = folder.clone();
            match disks.ask(deadline, move || fs::canonicalize(path)).await {
                Some(Ok(canonical)) => temporary.push(canonical),
                // The path of an attachment has no symbolic links, and not every system has all of these.
                Some(Err(_)) => {}
                None => return Err(StoreError::failed(&folder, LATE)),
            }
        }
        Ok(Self {
            disks,
            ..Self::new(copies, temporary.into())
        })
    }

    pub fn new(copies: Arc<Path>, temporary: Arc<[PathBuf]>) -> Self {
        Self {
            copies,
            temporary,
            disks: Disks::new(),
            look: |path| fs::metadata(path),
        }
    }

    /// The most characters that this one adds to a text, whichever file the agent gets.
    pub fn characters(&self, attachment: &Attachment) -> usize {
        let own = attachment.path.as_deref().map_or(0, |path| {
            let line = match attachment.kind {
                AttachmentKind::Folder => format!("{path}/"),
                AttachmentKind::Picture | AttachmentKind::File => path.to_owned(),
            };
            read_length(&line)
        });
        let copy = self.copy(attachment).map_or(0, |path| read_length(&path));
        if is_converted(attachment) {
            // The copy goes as a picture, and the person's own file as a file, each on a line of its own.
            2 + own + copy
        } else {
            // Of the two paths only one goes, and it has a line of its own.
            1 + own.max(copy)
        }
    }

    /// Fails with the first one that is not there any more. For a picture, its copy is enough.
    pub async fn are_there(&self, attachments: &[Attachment]) -> Result<(), Unsendable> {
        let deadline = Instant::now() + PATIENCE;
        for attachment in attachments {
            let path = self.copy(attachment).or_else(|| attachment.path.clone());
            let (path, look) = (path.unwrap_or_default(), self.look);
            let about = self.disks.ask(deadline, move || look(Path::new(&path)));
            let reason = match about.await {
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
        let parts = self.disks.ask(Instant::now() + PATIENCE, looked).await;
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
    pub fn copy(&self, attachment: &Attachment) -> Option<String> {
        let copy = attachment.copy.as_ref()?;
        let path = self.copies.join(&attachment.id).join(&copy.file);
        // The app keeps its data in a folder of macOS, where every path is valid UTF-8.
        Some(path.to_string_lossy().into_owned())
    }
}

/// The characters of a path as the agent reads it in a text.
fn read_length(path: &str) -> usize {
    plain_or_address(path).chars().count()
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
