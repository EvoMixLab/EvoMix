//! Which file or folder Claude Code would really read. Its own dialog says where a link leads, but its hook
//! only names the link.

use std::path::{Component, Path, PathBuf};
use std::time::Duration;
use std::{env, io};

use serde_json::Value;
use tokio::task::spawn_blocking;
use tokio::time::timeout;

use crate::acp::hook_types::PermissionRequestHook;

const LIMIT: Duration = Duration::from_secs(2);

/// `None` for a tool that reads nothing, and if the disk does not say it in time.
pub(super) async fn real_place(hook: &PermissionRequestHook) -> Option<String> {
    let named = |field| hook.tool_input.get(field).and_then(Value::as_str);
    let path = match hook.tool_name.as_str() {
        "Read" => named("file_path")?,
        "Glob" | "Grep" => named("path").unwrap_or_default(),
        _ => return None,
    };
    let path = whole(Path::new(hook.cwd.as_deref()?), path)?;
    let problem = match timeout(LIMIT, spawn_blocking(move || real(&path))).await {
        Ok(Ok(Ok(place))) => return place.into_os_string().into_string().ok(),
        Ok(Ok(Err(error))) => error.to_string(),
        Ok(Err(error)) => error.to_string(),
        Err(_) => "the disk does not answer".to_owned(),
    };
    tracing::warn!(%problem, "nobody can tell what Claude Code wants to read");
    None
}

/// As Claude Code puts a path together: `..` removes the part before it, even if that is a link.
fn whole(folder: &Path, path: &str) -> Option<PathBuf> {
    let path = match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            env::home_dir()?.join(rest.trim_start_matches('/'))
        }
        _ => folder.join(path),
    };
    let mut whole = PathBuf::new();
    for part in path.components() {
        if part == Component::ParentDir {
            whole.pop();
        } else {
            whole.push(part);
        }
    }
    Some(whole)
}

/// Something that is not there has the real path of its folder. A link that leads nowhere is an error.
fn real(path: &Path) -> io::Result<PathBuf> {
    match path.canonicalize() {
        Err(error)
            if error.kind() == io::ErrorKind::NotFound && path.symlink_metadata().is_err() =>
        {
            match (path.parent(), path.file_name()) {
                (Some(folder), Some(name)) => Ok(real(folder)?.join(name)),
                _ => Err(error),
            }
        }
        place => place,
    }
}
