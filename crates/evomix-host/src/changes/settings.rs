use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::{fs, io};

use tokio::process::Command;
use tokio::task::spawn_blocking;

use super::git::{failed, run};
use super::{Git, GitError, Root};

/// The settings that are passed on, and what Git does without them if the store could have another one.
const PASSED_ON: [(&str, Option<&str>); 7] = [
    ("core.autocrlf", None),
    ("core.eol", None),
    (IGNORE_CASE, Some("false")),
    (PRECOMPOSE_UNICODE, Some("false")),
    ("core.symlinks", Some("true")),
    ("core.sparseCheckout", Some("false")),
    ("core.sparseCheckoutCone", None),
];
const IGNORE_CASE: &str = "core.ignoreCase";
const PRECOMPOSE_UNICODE: &str = "core.precomposeUnicode";

/// The settings that name a file, and the place of this file without them.
const FILES: [(&str, &str); 2] = [
    ("core.excludesFile", "git/ignore"),
    ("core.attributesFile", "git/attributes"),
];

/// What decides how files are read. Everything else in the settings is left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    options: Vec<(&'static str, OsString)>,
    /// Whether the names of contents are made with SHA-256.
    pub sha256: bool,
    /// Whether the person's own Git notices that a file has become executable.
    pub file_mode: bool,
}

impl Settings {
    /// Asks the person's Git, and the disk about a folder without a repository.
    pub async fn read(git: &Git, root: &Root) -> Result<Self, GitError> {
        let own = root.git.as_ref().map(|git| git.own.as_path());
        let mut command = git.reading(own);
        command.args(["config", "--list", "-z"]);
        let printed = run("config", command, Vec::new()).await?;
        let mut known = Known::from(printed.output.as_slice());
        // Without the settings of a repository in a format that it does not know, Git only warns.
        if own.is_some()
            && known.get("core.repositoryFormatVersion").is_none()
            && !printed.errors.is_empty()
        {
            return Err(failed("config", printed.last_errors()));
        }
        if own.is_none() {
            let folder = root.folder.clone();
            let asked = spawn_blocking(move || ignores_capitals(&folder)).await;
            let ignores_capitals = asked.unwrap_or_else(|error| Err(error.into()));
            known.add_what_init_would(
                ignores_capitals.map_err(|error| GitError::from_system("config", &error))?,
            );
        }
        Ok(Self {
            options: known.options(git),
            sha256: known.get("extensions.objectFormat") == Some(b"sha256"),
            file_mode: known.get("core.fileMode").is_none_or(is_on),
        })
    }

    /// Adds them to a command that does not have its name yet.
    pub fn apply(&self, command: &mut Command) {
        for (name, value) in &self.options {
            let mut option = OsString::from(name);
            option.push("=");
            option.push(value);
            command.arg("-c").arg(option);
        }
    }
}

/// Names and values. The last one of a name counts.
struct Known(Vec<(String, Vec<u8>)>);

impl From<&[u8]> for Known {
    fn from(list: &[u8]) -> Self {
        let entries = list
            .split(|byte| *byte == 0)
            .filter(|entry| !entry.is_empty());
        Self(
            entries
                .map(|entry| {
                    let mut parts = entry.splitn(2, |byte| *byte == b'\n');
                    let name = String::from_utf8_lossy(parts.next().unwrap_or_default());
                    // A name without a value means yes.
                    (name.into_owned(), parts.next().unwrap_or(b"true").to_vec())
                })
                .collect(),
        )
    }
}

impl Known {
    fn get(&self, name: &str) -> Option<&[u8]> {
        let mut latest_first = self.0.iter().rev();
        let found = latest_first.find(|(known, _)| known.eq_ignore_ascii_case(name));
        found.map(|(_, value)| value.as_slice())
    }

    /// `git init` asks the disk, and writes what it learns into the settings of the repository.
    fn add_what_init_would(&mut self, ignores_capitals: bool) {
        if ignores_capitals {
            self.0.push((IGNORE_CASE.to_owned(), b"true".to_vec()));
        }
        if cfg!(target_os = "macos") && self.get(PRECOMPOSE_UNICODE).is_none() {
            self.0
                .push((PRECOMPOSE_UNICODE.to_owned(), b"true".to_vec()));
        }
    }

    fn options(&self, git: &Git) -> Vec<(&'static str, OsString)> {
        let mut options = Vec::new();
        for (name, otherwise) in PASSED_ON {
            if let Some(value) = self.get(name).or(otherwise.map(str::as_bytes)) {
                options.push((name, OsString::from_vec(value.to_vec())));
            }
        }
        let home = git.variable("HOME").map(Path::new);
        let settings = match git.variable("XDG_CONFIG_HOME") {
            Some(folder) if !folder.is_empty() => Some(PathBuf::from(folder)),
            _ => home.map(|home| home.join(".config")),
        };
        for (name, place) in FILES {
            let path = match self.get(name) {
                Some(path) => Some(absolute(path, home)),
                None => settings.as_ref().map(|settings| settings.join(place)),
            };
            options.extend(path.map(|path| (name, path.into_os_string())));
        }
        options
    }
}

/// Git would look for `~` in the home folder that it gets from us.
fn absolute(path: &[u8], home: Option<&Path>) -> PathBuf {
    match (path.strip_prefix(b"~/"), home) {
        (Some(inner), Some(home)) => home.join(OsStr::from_bytes(inner)),
        _ => PathBuf::from(OsStr::from_bytes(path)),
    }
}

fn is_on(value: &[u8]) -> bool {
    let off: [&[u8]; 5] = [b"false", b"no", b"off", b"0", b""];
    !off.iter().any(|off| value.eq_ignore_ascii_case(off))
}

/// Whether the disk takes `Read me` and `rEAD ME` for the same name. A name that is there shows it.
fn ignores_capitals(folder: &Path) -> io::Result<bool> {
    for entry in fs::read_dir(folder)? {
        let name = entry?.file_name();
        let turned: Vec<u8> = name.as_bytes().iter().map(turned).collect();
        if turned == name.as_bytes() {
            continue;
        }
        let number = |name: &OsStr| {
            let about = folder.join(name).symlink_metadata().ok()?;
            Some((about.dev(), about.ino()))
        };
        return Ok(number(&name) == number(OsStr::from_bytes(&turned)));
    }
    Ok(false)
}

fn turned(letter: &u8) -> u8 {
    if letter.is_ascii_lowercase() {
        letter.to_ascii_uppercase()
    } else {
        letter.to_ascii_lowercase()
    }
}
