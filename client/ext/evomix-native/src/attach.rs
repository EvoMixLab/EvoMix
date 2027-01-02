//! The files that the screens hand over to the host, as paths on this computer.

use std::path::{Path, PathBuf};

use evomix_host::{AttachError, Source, Uncleaned};
use evomix_protocol as protocol;
use nsh_core::prelude::*;
use url::Url;

use crate::attachment::Attachment;
use crate::host::ask;
use crate::problem::Problem;

/// The path of a file that the screens name: an absolute path, or a `file:` address whose bytes are
/// kept as they are. Anything else is not a file on this computer.
pub fn path_of(file: &str) -> Option<PathBuf> {
    if file.starts_with('/') {
        return Some(PathBuf::from(file));
    }
    let address = Url::parse(file).ok()?;
    if address.scheme() != "file" {
        return None;
    }
    address.to_file_path().ok()
}

/// What the screens get back when something is added: what was added, or why it was not.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Attached {
    /// What was added, with the address of its copy.
    #[prop(nullable)]
    pub attachment: Option<Attachment>,
    /// Why it was not added.
    #[prop(nullable)]
    pub problem: Option<Problem>,
}

impl Attached {
    fn refused(problem: Problem) -> Self {
        Self {
            attachment: None,
            problem: Some(problem),
        }
    }
}

impl From<Result<(protocol::Attachment, Option<String>), Problem>> for Attached {
    fn from(added: Result<(protocol::Attachment, Option<String>), Problem>) -> Self {
        match added {
            Ok((attachment, copy)) => Self {
                attachment: Some(Attachment::new(&attachment, copy)),
                problem: None,
            },
            Err(problem) => Self::refused(problem),
        }
    }
}

/// Adds a file or a folder, named by its path or by a `file:` address.
pub async fn from_file(file: String) -> Attached {
    let Some(path) = path_of(&file) else {
        return Attached::refused(Problem::adding(&file, AttachError::Missing));
    };
    added(name_of(&path), Source::Path(path)).await
}

/// Adds what has no file of its own, such as a picture from the clipboard.
pub async fn from_data(name: String, bytes: Vec<u8>) -> Attached {
    added(name.clone(), Source::Data { name, bytes }).await
}

async fn added(name: String, source: Source) -> Attached {
    ask(move |host| async move {
        let attachment = host
            .attach(source)
            .await
            .map_err(|error| Problem::adding(&name, error))?;
        let copy = host.copy_of(&attachment);
        Ok::<_, Problem>((attachment, copy))
    })
    .await
    .into()
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

/// Takes an attachment out of its message, which has not been sent, and removes its copy.
pub async fn detach(attachment: String) -> Option<Problem> {
    let id = attachment.clone();
    ask(move |host| async move {
        host.detach(&attachment).await.map_err(|error| Problem {
            attachment: Some(id),
            ..Problem::from(error)
        })
    })
    .await
    .err()
}

/// Removes what earlier runs have left, except the attachments that the ids name.
pub async fn keep(ids: Vec<String>) -> Vec<Problem> {
    let kept = ask(move |host| async move { Ok::<_, Problem>(host.keep_attachments(&ids).await) });
    problems(kept.await)
}

/// Removes the copies of the attachments of deleted sessions.
pub async fn clean() -> Vec<Problem> {
    let cleaned = ask(|host| async move { Ok::<_, Problem>(host.clean_attachments().await) });
    problems(cleaned.await)
}

fn problems(found: Result<Vec<Uncleaned>, Problem>) -> Vec<Problem> {
    match found {
        Ok(left) => left.into_iter().map(Problem::from).collect(),
        Err(problem) => vec![problem],
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::ffi::OsStrExt;

    use super::*;

    #[test]
    fn a_file_address_gives_its_path_with_the_bytes_kept() {
        let path = path_of("file:///data/a%20b%FF.png");

        assert_eq!(
            path.as_deref().map(|path| path.as_os_str().as_bytes()),
            Some(&b"/data/a b\xFF.png"[..])
        );
    }

    #[test]
    fn an_absolute_path_is_kept() {
        assert_eq!(path_of("/data/a.png"), Some(PathBuf::from("/data/a.png")));
    }

    #[test]
    fn a_relative_path_gives_none() {
        assert_eq!(path_of("a.png"), None);
    }

    #[test]
    fn a_web_address_gives_none() {
        assert_eq!(path_of("https://example.com/a.png"), None);
    }

    #[test]
    fn a_file_address_of_another_computer_gives_none() {
        assert_eq!(path_of("file://other.example/data/a.png"), None);
    }
}
