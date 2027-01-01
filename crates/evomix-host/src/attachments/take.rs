use std::fs::{self, DirBuilder, File, Metadata, Permissions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::Path;
use std::time::UNIX_EPOCH;

use evomix_protocol::{Attachment, AttachmentCopy, AttachmentKind};
use rustix::fs::{Mode, OFlags};
use tempfile::TempDir;

use super::convert::{Foreign, LONGEST_SIDE};
use super::format::{BEGINNING, Format, longer_side};
use super::{AttachError, Source, name};

/// The most bytes of a copy.
pub(super) const LARGEST: u64 = 50_000_000;

/// What was taken in. The folder of its copy goes away with it, unless somebody keeps it.
pub(super) struct Taken {
    pub attachment: Attachment,
    pub folder: Option<TempDir>,
    /// The copy is still in this format, and has to be converted.
    pub foreign: Option<Foreign>,
}

/// Looks at something, and copies it into this folder if EvoMix has to keep it.
pub(super) fn take(source: Source, attachments: &Path) -> Result<Taken, AttachError> {
    match source {
        Source::Path(path) => take_path(&path, attachments),
        Source::Data { name, bytes } => {
            let mut attachment = described(&name)?;
            attachment.size = Some(bytes.len() as u64);
            copied(attachment, &name, &bytes, attachments)
        }
    }
}

fn take_path(path: &Path, attachments: &Path) -> Result<Taken, AttachError> {
    let real = fs::canonicalize(path).map_err(closed)?;
    let about = fs::metadata(&real).map_err(closed)?;
    // Only the whole disk has no name.
    let name = real.file_name().ok_or(AttachError::Kind)?.to_string_lossy();
    let mut attachment = described(&name)?;
    attachment.path = name::plain(&real).map(ToOwned::to_owned);
    if about.is_file() {
        return take_file(attachment, &name, &real, attachments);
    }
    if !about.is_dir() {
        return Err(AttachError::Kind);
    }
    if attachment.path.is_none() {
        return Err(AttachError::Name);
    }
    fs::read_dir(&real).map_err(closed)?;
    attachment.kind = AttachmentKind::Folder;
    Ok(only_the_path(attachment))
}

fn take_file(
    mut attachment: Attachment,
    name: &str,
    path: &Path,
    attachments: &Path,
) -> Result<Taken, AttachError> {
    let mut file = open(path)?;
    // Before the content, so that a file that changes meanwhile counts as changed.
    let about = file.metadata().map_err(AttachError::Access)?;
    if !about.is_file() {
        return Err(AttachError::Kind);
    }
    attachment.size = Some(about.len());
    attachment.modified = modified(&about);
    let mut bytes = Vec::new();
    read(&mut file, BEGINNING, &mut bytes)?;
    if picture(name, &bytes).is_none() {
        return match attachment.path {
            Some(_) => Ok(only_the_path(attachment)),
            None => Err(AttachError::Name),
        };
    }
    // Reading it only to refuse it would take long on a slow disk.
    if about.len() > LARGEST {
        return Err(AttachError::LargePicture);
    }
    // It can have grown since then.
    read(&mut file, LARGEST + 1 - bytes.len() as u64, &mut bytes)?;
    copied(attachment, name, &bytes, attachments)
}

/// Writes a copy with this content, after checking it if it is a picture.
fn copied(
    mut attachment: Attachment,
    name: &str,
    bytes: &[u8],
    attachments: &Path,
) -> Result<Taken, AttachError> {
    let format = picture(name, bytes);
    if bytes.len() as u64 > LARGEST {
        return Err(match format {
            Some(_) => AttachError::LargePicture,
            None => AttachError::LargeData,
        });
    }
    let mut shrinks = false;
    if format.is_some() {
        shrinks = longer_side(bytes)? > LONGEST_SIDE;
        attachment.kind = AttachmentKind::Picture;
    }
    let folder = make_folder(&attachment.id, attachments)?;
    let file = name::of_copy(name, format);
    let made = folder.path().join(&file);
    let foreign = format.and_then(Format::converted_to).map(|format| Foreign {
        original: folder.path().join("original"),
        made: made.clone(),
        format,
        shrinks,
    });
    let copy = foreign.as_ref().map_or(&made, |foreign| &foreign.original);
    write(copy, bytes).map_err(AttachError::Copy)?;
    attachment.copy = Some(AttachmentCopy {
        file,
        converted: foreign.is_some(),
    });
    Ok(Taken {
        attachment,
        folder: Some(folder),
        foreign,
    })
}

fn only_the_path(attachment: Attachment) -> Taken {
    Taken {
        attachment,
        folder: None,
        foreign: None,
    }
}

/// Which picture this is, if an agent can get it.
fn picture(name: &str, bytes: &[u8]) -> Option<Format> {
    Format::of(bytes).filter(|format| {
        // Raw files of cameras begin like a TIFF.
        let is_raw = *format == Format::Tiff && name::says_no_picture(name);
        // Only macOS has a program that converts the others.
        !is_raw && (format.converted_to().is_none() || cfg!(target_os = "macos"))
    })
}

/// Makes the folder of a copy, and the one around it if there is none.
fn make_folder(id: &str, attachments: &Path) -> Result<TempDir, AttachError> {
    // A link could point anywhere, and EvoMix does not change what it points to.
    if fs::symlink_metadata(attachments).is_ok_and(|about| about.is_symlink()) {
        return Err(AttachError::Link);
    }
    make_folder_now(id, attachments).map_err(AttachError::Copy)
}

/// Creates the folder of a copy in the private folder of this account.
fn make_folder_now(id: &str, attachments: &Path) -> io::Result<TempDir> {
    // Only this account may look at what people have sent.
    let mut private = DirBuilder::new();
    private.recursive(true).mode(0o700).create(attachments)?;
    // It can have been there already, and be open to others.
    let rights = fs::metadata(attachments)?.permissions().mode();
    if rights & 0o077 != 0 {
        fs::set_permissions(attachments, Permissions::from_mode(rights & 0o700))?;
    }
    let mut builder = tempfile::Builder::new();
    let made = builder.prefix(id).rand_bytes(0).tempdir_in(attachments);
    // Its own text would name the path, and that has the name of the account.
    made.map_err(|error| error.kind().into())
}

/// A file with this name, of which nothing else is known yet.
fn described(name: &str) -> Result<Attachment, AttachError> {
    Ok(Attachment {
        id: name::identifier().map_err(AttachError::Copy)?,
        kind: AttachmentKind::File,
        name: name::shown(name),
        path: None,
        size: None,
        modified: None,
        copy: None,
    })
}

/// Does not wait, because there can be a pipe by now.
fn open(path: &Path) -> Result<File, AttachError> {
    let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let file = rustix::fs::open(path, flags, Mode::empty());
    file.map(File::from).map_err(|error| closed(error.into()))
}

fn read(file: &mut File, most: u64, bytes: &mut Vec<u8>) -> Result<(), AttachError> {
    let read = file.take(most).read_to_end(bytes);
    read.map(drop).map_err(AttachError::Access)
}

/// New bytes, because a copy that the system makes keeps the lock of the Finder, and nobody could
/// remove it.
fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut copy = File::create_new(path)?;
    copy.write_all(bytes)?;
    copy.sync_all()
}

/// Why something cannot be opened.
pub(super) fn closed(error: io::Error) -> AttachError {
    match error.kind() {
        ErrorKind::NotFound | ErrorKind::NotADirectory => AttachError::Missing,
        _ => AttachError::Access(error),
    }
}

/// When a file was last changed, in nanoseconds since 1970.
pub(super) fn modified(about: &Metadata) -> Option<u64> {
    let since = about.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    u64::try_from(since.as_nanos()).ok()
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use super::*;

    /// Somebody can put it there after the first look, and opening it would wait for a writer.
    #[test]
    fn a_pipe_in_the_place_of_a_file_is_refused_at_once() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let pipe = folder.path().join("login.png");
        assert!(Command::new("mkfifo").arg(&pipe).status()?.success());
        let attachment = described("login.png")?;
        let (done, result) = mpsc::channel();

        thread::spawn(move || {
            let refused = take_file(attachment, "login.png", &pipe, folder.path());
            let _ = done.send(matches!(refused, Err(AttachError::Kind)));
        });

        assert!(result.recv_timeout(Duration::from_secs(10))?);
        Ok(())
    }
}
