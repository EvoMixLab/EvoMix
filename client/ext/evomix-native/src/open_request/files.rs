//! From the change of an agent to what the panel shows of a file.

use evomix_protocol::{self as protocol, EditKind, FileEdit};

use super::read::name;
use super::{FileChange, FileKind, NotCompared};
use crate::exact::{Exact, Role};
use crate::request_line::RequestTopic;

impl FileChange {
    pub(super) fn new(edit: FileEdit, whole: bool) -> Self {
        let name = |text: &str| name(text, whole);
        let (kind, to, to_leads_to) = match &edit.kind {
            EditKind::Create => (FileKind::Create, None, None),
            EditKind::Change => (FileKind::Change, None, None),
            EditKind::Replace => (FileKind::Replace, None, None),
            EditKind::Delete => (FileKind::Delete, None, None),
            EditKind::Move { to, leads_to } => (
                FileKind::Move,
                Some(name(to)),
                leads_to.as_deref().map(name),
            ),
        };
        let [added, removed] = changed_lines(&edit.difference);
        Self {
            path: name(&edit.path),
            kind,
            to,
            to_leads_to,
            leads_to: edit.leads_to.as_deref().map(name),
            is_outside: edit.is_outside,
            difference: Exact::new(&edit.difference, Role::File, whole),
            added: added as f64,
            removed: removed as f64,
            not_compared: edit.not_compared.map(NotCompared::from),
        }
    }
}

/// How many lines are new, and how many are gone. The names of the two files can stand in front.
fn changed_lines(difference: &str) -> [usize; 2] {
    let begins = |line: &str| line.starts_with("@@");
    let has_parts = difference.lines().any(begins);
    let lines = difference.lines();
    let lines = lines.skip_while(|line| has_parts && !begins(line));
    let mut counts = [0; 2];
    for line in lines {
        match line.as_bytes().first() {
            Some(b'+') => counts[0] += 1,
            Some(b'-') => counts[1] += 1,
            _ => {}
        }
    }
    counts
}

impl From<FileKind> for RequestTopic {
    fn from(kind: FileKind) -> Self {
        match kind {
            FileKind::Create => Self::Create,
            FileKind::Change | FileKind::Replace => Self::Change,
            FileKind::Delete => Self::Delete,
            FileKind::Move => Self::Move,
        }
    }
}

impl From<protocol::NotCompared> for NotCompared {
    fn from(reason: protocol::NotCompared) -> Self {
        match reason {
            protocol::NotCompared::TooBig => Self::TooBig,
            protocol::NotCompared::NotText => Self::NotText,
            protocol::NotCompared::NotFound => Self::NotFound,
            protocol::NotCompared::NotReadable => Self::NotReadable,
            protocol::NotCompared::Unclear => Self::Unclear,
        }
    }
}
