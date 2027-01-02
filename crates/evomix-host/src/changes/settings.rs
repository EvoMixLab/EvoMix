use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use tokio::join;
use tokio::process::Command;
use tokio::task::spawn_blocking;

use super::git::{failed, run};
use super::roots::identity;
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
        let mut command = git.reading(root);
        command.args(["config", "--list", "-z"]);
        let (sha256, list) = join!(uses_sha256(git, root), run("config", command, Vec::new()));
        // First, because without a repository that Git can use, the list would lack its settings.
        let sha256 = sha256?;
        let mut known = Known::from(list?.output.as_slice());
        if known.get("core.worktree").is_some() {
            has_its_files_here(git, root).await?;
        }
        if root.git.is_none() {
            let folder = root.folder.clone();
            let asked = spawn_blocking(move || disk_ignores_capitals(&folder)).await;
            let asked = asked.map_err(|error| GitError::from_system("config", &error.into()))?;
            known.add_what_init_would(asked);
        }
        Ok(Self {
            options: known.options(git),
            sha256,
            file_mode: known.get("core.fileMode").is_none_or(is_on),
        })
    }

    /// Adds them to a command that does not have its name yet. Not to one without a folder, because a
    /// file that the repository names could then hide what has changed.
    pub fn apply(&self, command: &mut Command) {
        for (name, value) in &self.options {
            let mut option = OsString::from(name);
            option.push("=");
            option.push(value);
            command.arg("-c").arg(option);
        }
    }

    pub(super) fn ignores_capitals(&self) -> bool {
        self.is_on(IGNORE_CASE)
    }

    fn is_on(&self, name: &str) -> bool {
        let mut options = self.options.iter();
        options.any(|(known, value)| *known == name && is_on(value.as_bytes()))
    }
}

/// Asks Git itself, because it does not take the format, or whether there are files, from every place that
/// `config --list` lists.
async fn uses_sha256(git: &Git, root: &Root) -> Result<bool, GitError> {
    if root.git.is_none() {
        return Ok(false);
    }
    let mut command = git.reading(root);
    command.args(["rev-parse", "--show-object-format", "--is-bare-repository"]);
    let printed = run("rev-parse", command, Vec::new()).await?.output;
    let reason = match printed.as_slice() {
        b"sha1\nfalse\n" => return Ok(false),
        b"sha256\nfalse\n" => return Ok(true),
        b"sha1\ntrue\n" | b"sha256\ntrue\n" => {
            "this repository is bare, so it has no files".to_owned()
        }
        other => format!("it printed {:?}", String::from_utf8_lossy(other)),
    };
    Err(failed("rev-parse", reason))
}

/// Fails if the files of the repository are in another folder. In a submodule, the setting names this one.
async fn has_its_files_here(git: &Git, root: &Root) -> Result<(), GitError> {
    let mut command = git.reading(root);
    command.args(["rev-parse", "--show-toplevel"]);
    let printed = run("rev-parse", command, Vec::new()).await?.output;
    let top = printed.strip_suffix(b"\n").unwrap_or(&printed);
    let top = PathBuf::from(OsString::from_vec(top.to_vec()));
    let reason = format!("the files of this repository are in {}", top.display());
    let folder = root.folder.clone();
    let asked = spawn_blocking(move || identity(&top) == identity(&folder)).await;
    match asked.map_err(|error| GitError::from_system("rev-parse", &error.into()))? {
        true => Ok(()),
        false => Err(failed("rev-parse", reason)),
    }
}

/// Names and values. The last one of a name counts.
struct Known(Vec<(String, Vec<u8>)>);

impl From<&[u8]> for Known {
    /// Reads what `config --list -z` prints.
    fn from(list: &[u8]) -> Self {
        let settings = list.split(|byte| *byte == 0).map(|setting| {
            let mut setting = setting.splitn(2, |byte| *byte == b'\n');
            let name = String::from_utf8_lossy(setting.next().unwrap_or_default());
            // A name without a value means yes.
            let value = setting.next().unwrap_or(b"true");
            (name.into_owned(), value.to_vec())
        });
        Self(settings.collect())
    }
}

impl Known {
    fn get(&self, name: &str) -> Option<&[u8]> {
        let mut last_first = self.0.iter().rev();
        let found = last_first.find(|(known, _)| known.eq_ignore_ascii_case(name));
        found.map(|(_, value)| value.as_slice())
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
            self.0.push((name.to_owned(), b"true".to_vec()));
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

/// Whether the disk takes `Notes` and `nOTES` for the same name. Any name with a letter shows it, in the folder
/// or in those around it on the same disk. Without one, it is taken for a disk as the system makes them.
pub(super) fn disk_ignores_capitals(folder: &Path) -> bool {
    let disk = |place: &Path| number(place).map(|(disk, _)| disk);
    let around = folder
        .ancestors()
        .take_while(|place| disk(place) == disk(folder));
    around
        .filter_map(|place| fs::read_dir(place).ok())
        .flat_map(Iterator::flatten)
        .find_map(|entry| has_two_names(&entry.path()))
        .unwrap_or(cfg!(target_os = "macos"))
}

/// Whether this is also there with other capitals, if its name has a letter.
fn has_two_names(place: &Path) -> Option<bool> {
    let name = place.file_name()?.as_bytes();
    let other: Vec<u8> = name.iter().map(turned).collect();
    if other == name {
        return None;
    }
    let this = number(place)?;
    let other = place.with_file_name(OsStr::from_bytes(&other));
    Some(number(&other) == Some(this))
}

/// What tells a file or a folder from all others, whatever its name is.
pub(super) type Number = (u64, u64);

pub(super) fn number(place: &Path) -> Option<Number> {
    let about = place.symlink_metadata().ok()?;
    Some((about.dev(), about.ino()))
}

fn turned(letter: &u8) -> u8 {
    if letter.is_ascii_lowercase() {
        letter.to_ascii_uppercase()
    } else {
        letter.to_ascii_lowercase()
    }
}
