//! Which file or folder Claude Code would really read. Its own dialog says where a link leads, but its hook
//! only names the link.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

use agent_client_protocol::v1::schema::RequestPermissionRequest;
use serde_json::{Value, json};
use tokio::time::Instant;
use unicode_normalization::UnicodeNormalization;

use crate::acp::permissions::PermissionContext;
use crate::attachments::disks::Disks;

/// One for all sessions, because all of them share the threads.
pub(super) static DISKS: LazyLock<Disks> = LazyLock::new(Disks::new);

pub(super) const LIMIT: Duration = Duration::from_secs(2);

/// Nobody can tell from a path in these what it is. The first two, which are the same on macOS, name another
/// computer, and only looking such a path up can already contact it. The next three are other names of macOS
/// for any file. And in the last one, each program finds something else.
pub(super) const UNCLEAR: [&str; 6] = [
    "/net",
    "/System/Volumes/Data/net",
    "/.vol",
    "/.nofollow",
    "/.resolve",
    "/dev/fd",
];

/// As many as Linux follows in one path.
const MOST_LINKS: usize = 40;

/// In a pattern, a name with one of these can stand for several files. Claude Code searches in the folder
/// before the first one, also if a backslash is in front of it.
const SIGNS: [char; 4] = ['*', '?', '[', '{'];

/// Adds nothing for a tool that reads nothing, and if nobody can tell.
pub(super) async fn add_place(
    request: &mut RequestPermissionRequest,
    context: &PermissionContext,
    home: Option<&Path>,
) {
    if let Some(place) = real_place(context, home).await {
        let meta = request.meta.get_or_insert_default();
        meta.insert("evomix/reads".to_owned(), json!(place));
    }
}

async fn real_place(context: &PermissionContext, home: Option<&Path>) -> Option<String> {
    let named = |field| context.tool_input.get(field).and_then(Value::as_str);
    let path = match context.tool_name.as_str() {
        "Read" => named("file_path")?,
        "Glob" => {
            let folder = folder_of(named("pattern").unwrap_or_default());
            folder.or(named("path")).unwrap_or_default()
        }
        "Grep" => named("path").unwrap_or_default(),
        _ => return None,
    };
    if path.starts_with(is_blank) || path.ends_with(is_blank) {
        return None;
    }
    let folder = Path::new(context.cwd.as_deref()?);
    // Claude Code looks for this form of a name, whatever the model has written.
    let path: String = path.nfc().collect();
    let path = match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            home?.join(rest.trim_start_matches('/'))
        }
        _ => folder.join(&path),
    };
    let path = without_dots(&path);
    let look = move || real(&path, &UNCLEAR);
    let place = DISKS.ask(Instant::now() + LIMIT, look).await;
    let place = place.unwrap_or_else(|| Err(io::ErrorKind::TimedOut.into()));
    let place = place.inspect_err(|error| {
        tracing::warn!(%error, "nobody can tell what Claude Code wants to read");
    });
    place.ok()?.into_os_string().into_string().ok()
}

/// Claude Code can leave these out, and then reads another place than the one that stands there.
fn is_blank(letter: char) -> bool {
    letter.is_whitespace() || letter == '\u{feff}'
}

/// Where an absolute pattern says to search. Then Claude Code leaves the path aside. With a blank in front it
/// is a relative one.
fn folder_of(pattern: &str) -> Option<&str> {
    if !pattern.starts_with('/') {
        return None;
    }
    let before_signs = pattern.find(SIGNS).map(|sign| &pattern[..sign]);
    // Without a sign, Claude Code looks for the last name in the folder above, also if a slash follows.
    let name = before_signs.unwrap_or(pattern.trim_end_matches('/'));
    let (folder, _) = name.rsplit_once('/').unwrap_or_default();
    let folder = folder.trim_end_matches('/');
    Some(if folder.is_empty() { "/" } else { folder })
}

/// Claude Code does that before it follows links, so `..` removes the part before it, even if that is one.
fn without_dots(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        if part == Component::ParentDir {
            plain.pop();
        } else {
            plain.push(part);
        }
    }
    plain
}

/// Not `canonicalize`, which looks up everything in `unclear` too, and fails if nothing is there.
pub(super) fn real(path: &Path, unclear: &[impl AsRef<Path>]) -> io::Result<PathBuf> {
    let mut place = PathBuf::new();
    let mut parts: Vec<OsString> = backwards(path).collect();
    let mut links = 0;
    while let Some(part) = parts.pop() {
        if part == ".." {
            place.pop();
            continue;
        }
        place.push(part);
        if unclear.iter().any(|folder| is_in(&place, folder.as_ref())) {
            return Err(io::Error::other("a path there can be anything"));
        }
        match place.read_link() {
            // Each program finds something else there, or even another root behind a link that says `/`.
            Ok(_) if place.starts_with("/proc") => {
                return Err(io::Error::other("a link of a process can lead anywhere"));
            }
            Ok(target) if links < MOST_LINKS => {
                links += 1;
                place.pop();
                parts.extend(backwards(&target));
            }
            Ok(_) => return Err(io::Error::other("the links have no end")),
            Err(error) if is_no_link(&error) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(place)
}

/// For some disks, big and small letters are the same, and so are `s` and the old letter `\u{17f}`.
fn is_in(path: &Path, folder: &Path) -> bool {
    let big = |path: &Path| PathBuf::from(path.to_string_lossy().to_uppercase());
    big(path).starts_with(big(folder))
}

fn backwards(path: &Path) -> impl Iterator<Item = OsString> {
    let parts = path.iter().filter(|part| *part != ".");
    parts.rev().map(OsStr::to_owned)
}

fn is_no_link(error: &io::Error) -> bool {
    use io::ErrorKind::{InvalidInput, NotADirectory, NotFound};
    matches!(error.kind(), InvalidInput | NotADirectory | NotFound)
}

#[cfg(test)]
mod tests;
