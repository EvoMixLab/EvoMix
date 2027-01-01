use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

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
        command.args(["config", "--list", "--show-scope", "-z"]);
        let printed = run("config", command, Vec::new()).await?;
        let mut known = Known::from(printed.output.as_slice());
        if let Some(git) = &root.git {
            // Git only warns if it does not know the format of a repository, and leaves out its settings.
            if !known.0.iter().any(|setting| setting.is_own) && !printed.errors.is_empty() {
                return Err(failed("config", printed.last_errors()));
            }
            // The worktrees of such a repository have files.
            if git.own == git.common && known.own("core.bare").is_some_and(is_on) {
                let reason = "this repository is bare, so it has no files";
                return Err(failed("config", reason.to_owned()));
            }
        } else {
            let folder = root.folder.clone();
            let asked = spawn_blocking(move || ignores_capitals(&folder)).await;
            let asked = asked.map_err(|error| GitError::from_system("config", &error.into()))?;
            known.add_what_init_would(asked);
        }
        Ok(Self {
            options: known.options(git),
            sha256: known.own("extensions.objectFormat") == Some(b"sha256"),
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

struct Setting {
    /// Whether the repository has it, and not the person or the computer.
    is_own: bool,
    name: String,
    value: Vec<u8>,
}

/// The last one of a name counts.
struct Known(Vec<Setting>);

impl From<&[u8]> for Known {
    /// Reads what `--list --show-scope -z` prints: where a setting comes from, and then its name and value.
    fn from(list: &[u8]) -> Self {
        let parts: Vec<&[u8]> = list.split(|byte| *byte == 0).collect();
        let settings = parts.as_chunks().0.iter().map(|[scope, setting]| {
            let mut setting = setting.splitn(2, |byte| *byte == b'\n');
            let name = String::from_utf8_lossy(setting.next().unwrap_or_default());
            Setting {
                is_own: matches!(*scope, b"local" | b"worktree"),
                name: name.into_owned(),
                // A name without a value means yes.
                value: setting.next().unwrap_or(b"true").to_vec(),
            }
        });
        Self(settings.collect())
    }
}

impl Known {
    fn get(&self, name: &str) -> Option<&[u8]> {
        self.last(|setting| setting.name.eq_ignore_ascii_case(name))
    }

    /// Git takes some settings only from the repository itself.
    fn own(&self, name: &str) -> Option<&[u8]> {
        self.last(|setting| setting.is_own && setting.name.eq_ignore_ascii_case(name))
    }

    fn last(&self, is_right: impl Fn(&Setting) -> bool) -> Option<&[u8]> {
        let found = self.0.iter().rev().find(|setting| is_right(setting));
        found.map(|setting| setting.value.as_slice())
    }

    /// `git init` asks the disk, and writes what it learns into the settings of the repository.
    fn add_what_init_would(&mut self, ignores_capitals: bool) {
        // Here it leaves the decision to the person, if there is one.
        let composes = cfg!(target_os = "macos") && self.get(PRECOMPOSE_UNICODE).is_none();
        let learned = [
            (IGNORE_CASE, ignores_capitals),
            (PRECOMPOSE_UNICODE, composes),
        ];
        for (name, _) in learned.into_iter().filter(|(_, is_so)| *is_so) {
            self.0.push(Setting {
                is_own: true,
                name: name.to_owned(),
                value: b"true".to_vec(),
            });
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
    // Since 2.52, this says that the file can be missing. That is never an error for these files.
    let path = path.strip_prefix(b":(optional)").unwrap_or(path);
    let path = match (path.strip_prefix(b"~"), home) {
        (Some(inner @ [b'/', ..]), Some(home)) => [home.as_os_str().as_bytes(), inner].concat(),
        _ => path.to_vec(),
    };
    PathBuf::from(OsString::from_vec(path))
}

fn is_on(value: &[u8]) -> bool {
    let off: [&[u8]; 5] = [b"false", b"no", b"off", b"0", b""];
    !off.iter().any(|off| value.eq_ignore_ascii_case(off))
}

/// Whether the disk takes `Notes` and `nOTES` for the same name. That of the folder shows it, or else the
/// name of one around it on the same disk.
fn ignores_capitals(folder: &Path) -> bool {
    let number = |place: &Path| {
        let about = place.symlink_metadata().ok()?;
        Some((about.dev(), about.ino()))
    };
    for place in folder.ancestors() {
        let (Some(around), Some(name)) = (place.parent(), place.file_name()) else {
            break;
        };
        let (this, parent) = (number(place), number(around));
        if this.map(|(disk, _)| disk) != parent.map(|(disk, _)| disk) {
            break;
        }
        let turned: Vec<u8> = name.as_bytes().iter().map(turned).collect();
        if turned != name.as_bytes() {
            return this == number(&around.join(OsStr::from_bytes(&turned)));
        }
    }
    false
}

fn turned(letter: &u8) -> u8 {
    if letter.is_ascii_lowercase() {
        letter.to_ascii_uppercase()
    } else {
        letter.to_ascii_lowercase()
    }
}
