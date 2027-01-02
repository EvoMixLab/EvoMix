//! Which file or folder Claude Code would really read. Its own dialog says where a link leads, but its hook
//! only names the link.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

use serde_json::Value;
use tokio::time::Instant;

use crate::acp::permissions::PermissionContext;
use crate::attachments::disks::Disks;

/// One for all sessions, because all of them share the threads.
static DISKS: LazyLock<Disks> = LazyLock::new(Disks::new);

const LIMIT: Duration = Duration::from_secs(2);

/// A path in these names another computer, and only looking it up can already contact that computer. The
/// second one is where macOS keeps the first.
const NETWORK: [&str; 2] = ["/net", "/System/Volumes/Data/net"];

/// As many as Linux follows in one path.
const MOST_LINKS: usize = 40;

/// In a pattern, a name with one of these can stand for several files.
const SIGNS: [char; 4] = ['*', '?', '[', '{'];

/// `None` for a tool that reads nothing, and if nobody can tell.
pub(super) async fn real_place(context: &PermissionContext, home: Option<&Path>) -> Option<String> {
    let named = |field| context.tool_input.get(field).and_then(Value::as_str);
    let path = match context.tool_name.as_str() {
        "Read" => named("file_path")?,
        "Glob" => named("pattern")
            .and_then(folder_of)
            .or(named("path"))
            .unwrap_or_default(),
        "Grep" => named("path").unwrap_or_default(),
        _ => return None,
    };
    // Claude Code can leave these out, and then reads another place than the one that stands there.
    let is_blank = |letter: char| letter.is_whitespace() || letter == '\u{feff}';
    if path.starts_with(is_blank) || path.ends_with(is_blank) {
        return None;
    }
    let folder = Path::new(context.cwd.as_deref()?);
    let path = match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            home?.join(rest.trim_start_matches('/'))
        }
        _ => folder.join(path),
    };
    let path = without_dots(&path);
    let look = move || real(&path, &NETWORK);
    let place = DISKS.ask(Instant::now() + LIMIT, look).await;
    let place = place.unwrap_or_else(|| Err(io::ErrorKind::TimedOut.into()));
    let place = place.inspect_err(|error| {
        tracing::warn!(%error, "nobody can tell what Claude Code wants to read");
    });
    place.ok()?.into_os_string().into_string().ok()
}

/// Where an absolute pattern says to search. Then Claude Code leaves the path aside.
fn folder_of(pattern: &str) -> Option<&str> {
    let fixed = pattern.split(SIGNS).next()?;
    let end = fixed.rfind('/')?;
    pattern.starts_with('/').then(|| &pattern[..=end])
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

/// Not `canonicalize`, which looks up everything in `network` too, and fails if nothing is there.
fn real(path: &Path, network: &[impl AsRef<Path>]) -> io::Result<PathBuf> {
    let mut place = PathBuf::new();
    let mut parts: Vec<OsString> = backwards(path).collect();
    let mut links = 0;
    while let Some(part) = parts.pop() {
        if part == ".." {
            place.pop();
            continue;
        }
        place.push(part);
        if network
            .iter()
            .any(|network| is_in(&place, network.as_ref()))
        {
            return Err(io::Error::other("it is on another computer"));
        }
        match place.read_link() {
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

/// For some disks, big and small letters are the same.
fn is_in(path: &Path, folder: &Path) -> bool {
    let small = |path: &Path| PathBuf::from(path.as_os_str().to_ascii_lowercase());
    small(path).starts_with(small(folder))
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
