use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Map, Value, json};
use tempfile::TempDir;

/// Every HTTP hook event routed on `/hook/<token>/<event>` (`SessionStart` arrives via curl POST).
pub const HOOK_EVENTS: [&str; 13] = [
    "SessionStart",
    "PreToolUse",
    "PermissionRequest",
    "PostToolUse",
    "PostToolUseFailure",
    "PermissionDenied",
    "MessageDisplay",
    "Stop",
    "StopFailure",
    "Interrupt",
    "SubagentStart",
    "SubagentStop",
    "UserPromptSubmit",
];

/// Turn-time HTTP hooks (`SessionStart` uses the single command curl bridge instead).
pub const HTTP_HOOK_EVENTS: [&str; 12] = [
    "PreToolUse",
    "PermissionRequest",
    "PostToolUse",
    "PostToolUseFailure",
    "PermissionDenied",
    "MessageDisplay",
    "Stop",
    "StopFailure",
    "Interrupt",
    "SubagentStart",
    "SubagentStop",
    "UserPromptSubmit",
];

/// Default approval expiry (30 minutes) from the approved specification.
pub const DEFAULT_APPROVAL_EXPIRY_SECS: u64 = 1800;

/// Extra seconds added to `PermissionRequest.timeout` so HTTP deny wins over hook timeout.
pub const PERMISSION_TIMEOUT_MARGIN_SECS: u64 = 60;

/// Settings timeout in seconds for one hook event. `approval_expiry == 0` disables adapter expiry.
pub fn hook_timeout_secs(event: &str, approval_expiry: Duration) -> u64 {
    match event {
        "PermissionRequest" => {
            let expiry_secs = if approval_expiry.is_zero() {
                DEFAULT_APPROVAL_EXPIRY_SECS
            } else {
                approval_expiry.as_secs()
            };
            expiry_secs.saturating_add(PERMISSION_TIMEOUT_MARGIN_SECS)
        }
        "Interrupt" => 30,
        _ => 10,
    }
}

fn is_executable_file(path: &Path) -> bool {
    path.is_file()
        && std::fs::metadata(path)
            .map(|meta| meta.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
}

/// Resolves an absolute `curl` executable path (macOS `/usr/bin/curl`, else `PATH` / `/bin/curl`).
pub fn resolve_curl_path() -> io::Result<PathBuf> {
    let system_curl = PathBuf::from("/usr/bin/curl");
    if cfg!(target_os = "macos") && is_executable_file(&system_curl) {
        return Ok(system_curl);
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            if !dir.is_absolute() {
                continue;
            }
            let candidate = dir.join("curl");
            if is_executable_file(&candidate) {
                return Ok(candidate);
            }
        }
    }
    for candidate in [system_curl, PathBuf::from("/bin/curl")] {
        if is_executable_file(&candidate) {
            return Ok(candidate);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "curl executable not found on PATH or in /usr/bin; curl is required for the SessionStart hook bridge",
    ))
}

fn quote_shell_path(path: &Path) -> io::Result<String> {
    let text = path.to_str().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "curl path is not valid UTF-8")
    })?;
    if text.contains('\'') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "curl path must not contain single quote characters",
        ));
    }
    let safe_unquoted = text
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'.' | b'_' | b'-'));
    if safe_unquoted {
        Ok(text.to_owned())
    } else {
        Ok(format!("'{text}'"))
    }
}

/// Builds the `--settings` JSON: one `type: "http"` hook per `HTTP_HOOK_EVENTS` entry plus one `SessionStart` command curl bridge.
///
/// Measured: `type: "http"` `SessionStart` sends zero HTTP requests in interactive Claude Code, while
/// a startup-only `command` hook forwarding stdin via `curl --data-binary @-` to our loopback endpoint
/// delivers every startup/resume reliably. All URLs are loopback-only with the random token.
pub fn build_settings_json(hook_base_url: &str, approval_expiry: Duration) -> io::Result<Value> {
    let base = hook_base_url.trim_end_matches('/');
    let curl = quote_shell_path(&resolve_curl_path()?)?;
    let session_start_url = format!("{base}/SessionStart");
    let bridge_command = format!(
        "{curl} -sS -m 5 -X POST -H 'Content-Type: application/json' --data-binary @- '{session_start_url}'"
    );

    let mut hooks = Map::new();
    hooks.insert(
        "SessionStart".to_owned(),
        json!([{
            "matcher": "",
            "hooks": [{
                "type": "command",
                "timeout": hook_timeout_secs("SessionStart", approval_expiry),
                "command": bridge_command,
            }]
        }]),
    );
    for event in HTTP_HOOK_EVENTS {
        let mut handler = json!({
            "type": "http",
            "url": format!("{base}/{event}"),
            "timeout": hook_timeout_secs(event, approval_expiry),
        });
        if event == "PermissionRequest"
            && let Some(object) = handler.as_object_mut()
        {
            object.insert("onFailure".to_owned(), json!("block"));
        }
        hooks.insert(event.to_owned(), json!([{ "hooks": [handler] }]));
    }
    Ok(json!({ "hooks": hooks }))
}

/// Owns the private `0700` temp directory and `0600` settings file, removing both on drop.
#[derive(Debug)]
pub struct TempSettings {
    dir: TempDir,
    path: PathBuf,
}

impl TempSettings {
    pub fn write(hook_base_url: &str, approval_expiry: Duration) -> io::Result<Self> {
        let dir = tempfile::Builder::new()
            .prefix("evomix-hooks-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()?;
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700))?;
        let path = dir.path().join("settings.json");
        let bytes =
            serde_json::to_vec_pretty(&build_settings_json(hook_base_url, approval_expiry)?)
                .map_err(io::Error::other)?;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        file.write_all(&bytes)?;
        drop(file);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        Ok(Self { dir, path })
    }

    pub fn settings_path(&self) -> &Path {
        &self.path
    }

    pub fn temp_dir(&self) -> &Path {
        self.dir.path()
    }
}
