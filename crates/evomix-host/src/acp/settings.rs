use std::ffi::OsStr;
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

/// The file next to the settings file from which `curl` reads its options.
const BRIDGE_OPTIONS_FILE: &str = "session-start.curl";

/// Extra seconds added to `PermissionRequest.timeout` so HTTP deny wins over hook timeout.
pub const PERMISSION_TIMEOUT_MARGIN_SECS: u64 = 60;

/// The agent reads a hook timeout as milliseconds in a 32-bit number, so this value stays below 2^31 ms.
pub const NO_EXPIRY_TIMEOUT_SECS: u64 = 2_000_000;

/// Settings timeout in seconds for one hook event. `approval_expiry == 0` disables adapter expiry.
pub fn hook_timeout_secs(event: &str, approval_expiry: Duration) -> u64 {
    match event {
        "PermissionRequest" if approval_expiry.is_zero() => NO_EXPIRY_TIMEOUT_SECS,
        "PermissionRequest" => approval_expiry
            .as_secs()
            .saturating_add(PERMISSION_TIMEOUT_MARGIN_SECS),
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

/// Resolves an absolute `curl` executable path: the system one on macOS, else the first usable one on `PATH`.
pub fn resolve_curl_path() -> io::Result<PathBuf> {
    let system_curl = PathBuf::from("/usr/bin/curl");
    if cfg!(target_os = "macos") && is_executable_file(&system_curl) {
        return Ok(system_curl);
    }
    search_curl(std::env::var_os("PATH").as_deref())
}

/// The first executable `curl` in the absolute folders of `path_var` whose names are valid UTF-8, then in the system folders.
fn search_curl(path_var: Option<&OsStr>) -> io::Result<PathBuf> {
    if let Some(path_var) = path_var {
        for dir in std::env::split_paths(path_var) {
            if !dir.is_absolute() || dir.to_str().is_none() {
                continue;
            }
            let candidate = dir.join("curl");
            if is_executable_file(&candidate) {
                return Ok(candidate);
            }
        }
    }
    for candidate in [PathBuf::from("/usr/bin/curl"), PathBuf::from("/bin/curl")] {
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
        let message = "The SessionStart hook cannot use its temporary folder, because the path of TMPDIR is not valid UTF-8. \
             Set TMPDIR to a folder whose path is valid UTF-8, then start the session again.";
        io::Error::new(io::ErrorKind::InvalidInput, message)
    })?;
    let safe_unquoted = text
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'.' | b'_' | b'-'));
    if safe_unquoted {
        Ok(text.to_owned())
    } else {
        // Nothing else is special between single quotes.
        Ok(format!("'{}'", text.replace('\'', r"'\''")))
    }
}

/// The options with which `curl` posts its standard input to the `SessionStart` URL.
///
/// A proxy cannot reach the loopback address, and it would learn the token in the URL.
fn bridge_options(hook_base_url: &str) -> String {
    let base = hook_base_url.trim_end_matches('/');
    format!(
        "url = \"{base}/SessionStart\"\n\
         noproxy = \"*\"\n\
         silent\n\
         show-error\n\
         max-time = 5\n\
         header = \"Content-Type: application/json\"\n\
         data-binary = \"@-\"\n"
    )
}

/// The `host:port` of the hook server.
fn hook_address(hook_base_url: &str) -> io::Result<&str> {
    hook_base_url
        .strip_prefix("http://")
        .and_then(|rest| rest.split('/').next())
        .filter(|address| !address.is_empty())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "The hook server has no http address",
            )
        })
}

/// Builds the `--settings` JSON: one `type: "http"` hook per `HTTP_HOOK_EVENTS` entry plus one `SessionStart` command curl bridge.
///
/// Measured: `type: "http"` `SessionStart` sends zero HTTP requests in interactive Claude Code, while
/// a startup-only `command` hook that posts stdin with `curl` to our loopback endpoint delivers every
/// startup/resume reliably. All URLs are loopback-only with the random token. The command names only the
/// file with the options of `curl`, because every user of the computer can read the arguments of a program.
///
/// With its Bash sandbox on, Claude Code asks in its terminal before it sends an HTTP hook to an address that is not
/// listed. The entry adds to the person's own list and does not switch the sandbox on.
pub fn build_settings_json(
    hook_base_url: &str,
    approval_expiry: Duration,
    bridge_options_path: &Path,
) -> io::Result<Value> {
    let base = hook_base_url.trim_end_matches('/');
    let curl = quote_shell_path(&resolve_curl_path()?)?;
    let options = quote_shell_path(bridge_options_path)?;
    // As its first argument, `-q` keeps `curl` from reading the person's own options.
    let bridge_command = format!("{curl} -q -K {options}");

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
    Ok(json!({
        "hooks": hooks,
        "sandbox": { "network": { "allowedDomains": [hook_address(base)?] } },
    }))
}

/// Writes a new file that only the owner can read.
fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(bytes)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

/// Owns the private `0700` temp directory with the settings file and the options of `curl`, and removes it on drop.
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
        let options_path = dir.path().join(BRIDGE_OPTIONS_FILE);
        write_private(&options_path, bridge_options(hook_base_url).as_bytes())?;
        let settings = build_settings_json(hook_base_url, approval_expiry, &options_path)?;
        let bytes = serde_json::to_vec_pretty(&settings).map_err(io::Error::other)?;
        let path = dir.path().join("settings.json");
        write_private(&path, &bytes)?;
        Ok(Self { dir, path })
    }

    pub fn settings_path(&self) -> &Path {
        &self.path
    }

    pub fn temp_dir(&self) -> &Path {
        self.dir.path()
    }
}

#[cfg(test)]
mod tests;
