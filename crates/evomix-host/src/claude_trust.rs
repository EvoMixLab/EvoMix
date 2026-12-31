//! A person's yes to a folder in EvoMix also counts for Claude Code, which would ask again in its
//! terminal. Its documentation names the entry for this:
//! <https://code.claude.com/docs/en/permissions#what-runs-before-you-trust-a-folder>

use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::{error, fmt};

use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde_json::value::RawValue;
use tempfile::Builder;
use unicode_normalization::UnicodeNormalization;

use crate::Environment;

const FILE: &str = ".claude.json";
const FOLDERS: &str = "projects";
const TRUSTED: &str = "hasTrustDialogAccepted";

/// How often the file is read again because somebody else has changed it meanwhile.
const ATTEMPTS: usize = 20;

/// Two sessions that start at the same time must not write over each other's entry.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// What a person's yes to a folder does for Claude Code.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaudeTrust {
    /// It counts for Claude Code too.
    Given,
    /// Claude Code asks at every start, because the folder is the home folder or lies around it. Trust covers
    /// all folders inside, so EvoMix does not give it.
    HomeFolder,
    /// Claude Code asks by itself. It has never run here, its variables do not say where its file and the home
    /// folder are, or the name of the folder is no text.
    NotSetUp,
}

/// Why a folder could not be added to the ones that Claude Code trusts.
#[derive(Debug)]
pub struct ClaudeTrustError {
    pub file: PathBuf,
    pub reason: io::Error,
}

impl fmt::Display for ClaudeTrustError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (file, reason) = (self.file.display(), &self.reason);
        write!(formatter, "EvoMix cannot change {file}: {reason}")
    }
}

impl error::Error for ClaudeTrustError {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        Some(&self.reason)
    }
}

/// Adds a folder to the ones that Claude Code trusts, once a person has said yes to it in EvoMix.
/// `folder` is the root of its Git repository, or the folder itself outside of one, without symbolic
/// links. Claude Code gets the variables in `environment`, which decide where its file is.
///
/// Nothing is written for the home folder and the ones around it, and nothing when Claude Code has never
/// run here. The result says so, because Claude Code then asks by itself.
pub async fn trust_in_claude_code(
    environment: &Environment,
    folder: &Path,
) -> Result<ClaudeTrust, ClaudeTrustError> {
    let home = environment.get("HOME");
    let settings = environment.get("CLAUDE_CONFIG_DIR");
    let settings = settings.filter(|path| !path.is_empty());
    let (Some(home), Some(place)) = (home, settings.or(home)) else {
        return Ok(ClaudeTrust::NotSetUp);
    };
    let (home, place) = (PathBuf::from(home), Path::new(place));
    // A relative path means something else in every folder.
    if home.is_relative() || place.is_relative() {
        return Ok(ClaudeTrust::NotSetUp);
    }
    let file = place.join(FILE);
    let (path, folder) = (file.clone(), folder.to_owned());
    let given = tokio::task::spawn_blocking(move || {
        let (Ok(home), Some(name)) = (fs::canonicalize(home), composed(&folder)) else {
            return Ok(ClaudeTrust::NotSetUp);
        };
        if holds(&folder, &home) {
            return Ok(ClaudeTrust::HomeFolder);
        }
        add(&path, &name, || ())
    });
    let given = given.await.unwrap_or_else(|error| Err(error.into()));
    given.map_err(|reason| ClaudeTrustError { file, reason })
}

/// Whether `inner` is this folder or lies in it. One folder can have several names that are no links, so
/// the folders themselves are compared as well.
fn holds(folder: &Path, inner: &Path) -> bool {
    let names = composed(inner).zip(composed(folder));
    if names.is_some_and(|(inner, folder)| Path::new(&inner).starts_with(folder)) {
        return true;
    }
    let identity = |path: &Path| fs::metadata(path).map(|data| (data.dev(), data.ino())).ok();
    let folder = identity(folder);
    folder.is_some() && inner.ancestors().any(|around| identity(around) == folder)
}

/// Claude Code looks for this form of a name, whatever the disk says. A name that is no text cannot
/// stand in the file.
fn composed(path: &Path) -> Option<String> {
    Some(path.to_str()?.nfc().collect())
}

/// `before_replacing` is for a test that changes the file in this moment.
fn add(path: &Path, folder: &str, mut before_replacing: impl FnMut()) -> io::Result<ClaudeTrust> {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let real = match fs::canonicalize(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(ClaudeTrust::NotSetUp),
        real => real?,
    };
    if !fs::metadata(&real)?.is_file() {
        return Err(io::Error::other("it is not a file"));
    }
    for _ in 0..ATTEMPTS {
        let old = fs::read_to_string(&real)?;
        let Some(new) = with_trust(&old, folder)? else {
            return Ok(ClaudeTrust::Given);
        };
        if replace(&real, &old, &new, &mut before_replacing)? {
            return Ok(ClaudeTrust::Given);
        }
    }
    Err(io::Error::other("another program changes it all the time"))
}

/// Returns false when the file does not hold the old text any more.
fn replace(
    real: &Path,
    old: &str,
    new: &str,
    before_replacing: &mut impl FnMut(),
) -> io::Result<bool> {
    // Only asks whether this is allowed, because a file that may not be written can still be replaced.
    drop(OpenOptions::new().write(true).open(real)?);
    let folder = real.parent().unwrap_or(Path::new("/"));
    let mut copy = Builder::new().prefix(FILE).tempfile_in(folder)?;
    copy.write_all(new.as_bytes())?;
    let permissions = fs::metadata(real)?.permissions();
    copy.as_file().set_permissions(permissions)?;
    copy.as_file().sync_all()?;
    before_replacing();
    if fs::read_to_string(real)? != old {
        return Ok(false);
    }
    copy.persist(real)?;
    Ok(true)
}

/// The text with trust in this folder, or nothing if it says so already. Everything else stays as it
/// is, byte for byte: a program that reads the file and writes it again would round large numbers.
fn with_trust(text: &str, folder: &str) -> io::Result<Option<String>> {
    let trust = format!("\"{TRUSTED}\":true");
    let folder_name = serde_json::to_string(folder)?;
    let entry = format!("{folder_name}:{{{trust}}}");

    let config = serde_json::from_str::<&RawValue>(text)?.get();
    let known = members(config, "the file")?;
    let Some(folders) = value_of(&known, FOLDERS) else {
        return Ok(Some(with_member(
            text,
            config,
            &known,
            &format!("\"{FOLDERS}\":{{{entry}}}"),
        )));
    };
    let known = members(folders, &format!("\"{FOLDERS}\""))?;
    let Some(about) = value_of(&known, folder) else {
        return Ok(Some(with_member(text, folders, &known, &entry)));
    };
    let known = members(about, "the entry of this folder")?;
    let Some(trusted) = value_of(&known, TRUSTED) else {
        return Ok(Some(with_member(text, about, &known, &trust)));
    };
    if trusted == "true" {
        return Ok(None);
    }
    let start = position(text, trusted);
    let (before, after) = (&text[..start], &text[start + trusted.len()..]);
    Ok(Some(format!("{before}true{after}")))
}

/// Puts a new member at the beginning of an object, which is a part of the text and has the `known` ones.
fn with_member(text: &str, object: &str, known: &[(String, &RawValue)], member: &str) -> String {
    let comma = if known.is_empty() { "" } else { "," };
    let (before, after) = text.split_at(position(text, object) + 1);
    format!("{before}{member}{comma}{after}")
}

fn position(text: &str, part: &str) -> usize {
    part.as_ptr() as usize - text.as_ptr() as usize
}

/// The value of a member as it stands in the text. The last one counts, as in JavaScript.
fn value_of<'text>(members: &[(String, &'text RawValue)], name: &str) -> Option<&'text str> {
    let found = members.iter().rev().find(|(known, _)| known == name);
    found.map(|(_, value)| value.get())
}

/// The members of an object, which is a part of the text with this `name`. The text is JSON, so the only
/// thing that can be wrong is that the part is something else.
fn members<'text>(object: &'text str, name: &str) -> io::Result<Vec<(String, &'text RawValue)>> {
    serde_json::from_str(object)
        .map(|Members(members)| members)
        .map_err(|_| io::Error::new(ErrorKind::InvalidData, format!("{name} is not an object")))
}

/// The members of an object in their order, with values that point into the text.
struct Members<'text>(Vec<(String, &'text RawValue)>);

impl<'text> Deserialize<'text> for Members<'text> {
    fn deserialize<D: Deserializer<'text>>(deserializer: D) -> Result<Self, D::Error> {
        struct Reader;

        impl<'text> Visitor<'text> for Reader {
            type Value = Members<'text>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an object")
            }

            fn visit_map<A: MapAccess<'text>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut members = Vec::new();
                while let Some(member) = map.next_entry()? {
                    members.push(member);
                }
                Ok(Members(members))
            }
        }

        deserializer.deserialize_map(Reader)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_between_reading_and_writing_is_not_lost() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let file = home.path().join(FILE);
        fs::write(&file, "{}")?;
        let mut changes = ["{\"first\":1}", "{\"first\":1,\"second\":2}"].into_iter();
        let mut failed = None;

        let given = add(&file, "/code", || {
            if let Some(change) = changes.next() {
                failed = fs::write(&file, change).err();
            }
        })?;

        assert!(failed.is_none(), "{failed:?}");
        assert_eq!(given, ClaudeTrust::Given);
        let trust = r#""projects":{"/code":{"hasTrustDialogAccepted":true}}"#;
        let expected = format!("{{{trust},\"first\":1,\"second\":2}}");
        assert_eq!(fs::read_to_string(&file)?, expected);
        Ok(())
    }

    #[test]
    fn a_file_that_never_stays_the_same_is_an_error_and_keeps_its_text() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let file = home.path().join(FILE);
        fs::write(&file, "{}")?;
        let mut number = 0;

        let failed = add(&file, "/code", || {
            number += 1;
            let _ = fs::write(&file, format!("{{\"number\":{number}}}"));
        });

        assert!(failed.is_err());
        assert_eq!(number, ATTEMPTS);
        assert_eq!(
            fs::read_to_string(&file)?,
            format!("{{\"number\":{number}}}")
        );
        Ok(())
    }
}
