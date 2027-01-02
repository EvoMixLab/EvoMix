//! The rights that Codex wants to have in addition to those of its sandbox.

use std::path::{Component, Path};

use evomix_protocol::{Detail, Place, Right};
use serde::Deserialize;
use serde_json::Value;

use crate::fields::{Fields, Unclear};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    access: Access,
    path: Target,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Access {
    Read,
    Write,
    Deny,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Target {
    Path { path: String },
    GlobPattern { pattern: String },
    Special { value: Value },
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Special {
    Root {},
    Minimal {},
    ProjectRoots {
        subpath: Option<String>,
    },
    Tmpdir {},
    SlashTmp {},
    Unknown {
        path: String,
        subpath: Option<String>,
    },
}

/// What is not a right is a detail.
pub fn read(mut profile: Fields) -> Result<(Vec<Right>, Vec<Detail>), Unclear> {
    let mut rights = Vec::new();
    let mut details = Vec::new();
    if let Some(mut files) = profile.take::<Fields>("fileSystem")? {
        let entries: Option<Vec<Entry>> = files.take("entries")?;
        rights.extend(entries.into_iter().flatten().map(Entry::right));
        // Codex repeats the entries in these older lists.
        let read: Option<Vec<String>> = files.take("read")?;
        rights.extend(paths(read).map(Right::Read));
        let write: Option<Vec<String>> = files.take("write")?;
        rights.extend(paths(write).map(Right::Write));
        details.extend(files.details());
    }
    if let Some(mut network) = profile.take::<Fields>("network")? {
        if network.take("enabled")? == Some(true) {
            rights.push(Right::Network);
        }
        details.extend(network.details());
    }
    details.extend(profile.details());
    Ok((once(rights), details))
}

fn paths(list: Option<Vec<String>>) -> impl Iterator<Item = Place> {
    list.into_iter().flatten().map(Place::Path)
}

fn once(rights: Vec<Right>) -> Vec<Right> {
    let mut kept = Vec::new();
    for right in rights {
        if !kept.contains(&right) {
            kept.push(right);
        }
    }
    kept
}

impl Entry {
    fn right(self) -> Right {
        let place = match self.path {
            Target::Path { path } => Place::Path(path),
            Target::GlobPattern { pattern } => Place::Pattern(pattern),
            Target::Special { value } => special(&value),
        };
        match self.access {
            Access::Read => Right::Read(place),
            Access::Write => Right::Write(place),
            Access::Deny => Right::Closed(place),
        }
    }
}

/// A place that only a later version of Codex knows is shown as Codex wrote it.
fn special(value: &Value) -> Place {
    match Special::deserialize(value) {
        Ok(Special::Root {}) => Place::WholeDisk,
        Ok(Special::Minimal {}) => Place::SystemFiles,
        Ok(Special::ProjectRoots { subpath }) if subpath.as_deref().is_none_or(is_inside) => {
            let folder = subpath.filter(|folder| !folder.is_empty());
            Place::Project { folder }
        }
        Ok(Special::Tmpdir {} | Special::SlashTmp {}) => Place::Temporary,
        Ok(Special::Unknown { path, subpath }) => Place::Other(match subpath {
            Some(subpath) => format!("{path}/{subpath}"),
            None => path,
        }),
        Ok(Special::ProjectRoots { .. }) | Err(_) => Place::Other(value.to_string()),
    }
}

/// Codex 0.160.0 also follows a folder that leads out of the project.
fn is_inside(folder: &str) -> bool {
    let mut parts = Path::new(folder).components();
    !folder.starts_with('~') && parts.all(|part| matches!(part, Component::Normal(_)))
}
