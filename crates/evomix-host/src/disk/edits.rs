//! What the host fills in for a request to change files.

use std::fs;
use std::path::Path;

use evomix_protocol::{EditKind, FileEdit};

use super::Refusal;
use super::compare::{added_text, compare};
use super::lead::{Location, Session};
use crate::agent::LARGEST_REQUEST;
use crate::difference::without_place;

impl Session {
    /// Where each change goes, and what it would replace if a file is there already. The changes are
    /// stored together with the request, so together they may not be larger than a request. This counts
    /// their text as it is. Escapes and the rest of the request are counted once the answer is in.
    pub(super) fn files(&self, edits: Vec<FileEdit>) -> Result<Vec<FileEdit>, Refusal> {
        let mut checked = Vec::with_capacity(edits.len());
        let mut stored = 0;
        for edit in edits {
            for entry in self.edit(edit)? {
                stored += entry.path.len() + entry.difference.len();
                if stored > LARGEST_REQUEST {
                    return Err(Refusal::TooBig);
                }
                checked.push(entry);
            }
        }
        Ok(checked)
    }

    fn edit(&self, edit: FileEdit) -> Result<Vec<FileEdit>, String> {
        let from = self.locate(&edit.path)?;
        let mut entry = FileEdit {
            leads_to: from.leads_to.clone(),
            is_outside: from.is_outside,
            ..edit.clone()
        };
        match &edit.kind {
            EditKind::Move { to, .. } => self.moved(entry, &from, to),
            EditKind::Create if is_file(&from.real) => {
                // Codex calls a new file `add`, even if one is there already. Then the change is to
                // that file, and the difference is to the text it would lose. If that cannot be
                // compared, the new text still shows, but not as if it were all that changes.
                let (difference, not_compared) = match edit.not_compared {
                    None => compare(&from.real, &added_text(&edit.difference)),
                    given => (String::new(), given),
                };
                entry.not_compared = not_compared;
                if not_compared.is_none() {
                    entry.kind = EditKind::Change;
                    entry.difference = difference;
                } else {
                    entry.kind = EditKind::Replace;
                    entry.difference = without_place(&edit.difference).to_owned();
                }
                Ok(vec![entry])
            }
            _ => Ok(vec![entry]),
        }
    }

    /// A move is one entry, and its destination may be a file that is there already. That file
    /// goes, so it gets an entry of its own.
    fn moved(
        &self,
        mut entry: FileEdit,
        from: &Location,
        to: &str,
    ) -> Result<Vec<FileEdit>, String> {
        let dest = self.locate(to)?;
        entry.is_outside = from.is_outside || dest.is_outside;
        entry.kind = EditKind::Move {
            to: to.to_owned(),
            leads_to: dest.leads_to.clone(),
        };
        let mut entries = vec![entry];
        if is_file(&dest.real) {
            let (difference, not_compared) = compare(&dest.real, "");
            entries.push(FileEdit {
                path: to.to_owned(),
                leads_to: dest.leads_to,
                is_outside: dest.is_outside,
                kind: EditKind::Delete,
                difference,
                not_compared,
            });
        }
        Ok(entries)
    }
}

fn is_file(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|metadata| metadata.is_file())
}
