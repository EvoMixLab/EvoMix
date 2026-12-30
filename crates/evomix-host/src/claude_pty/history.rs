//! The conversation a transcript holds, and what Claude Code has taken back from it.
//!
//! Claude Code keeps the rows of a message that was stopped early or rewound in the file, but
//! leaves them out of the chain that leads from the last row back through `parentUuid` (at a
//! summary through `logicalParentUuid`). A message counts, with everything up to the next
//! message, when its `user` row is on that chain.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;
use serde_json::Value;

use super::transcript::{Record, Transcript};

/// The part of a row that places it in the chain of the conversation.
#[derive(Deserialize)]
struct Link {
    #[serde(default)]
    uuid: Option<String>,
    #[serde(default, rename = "parentUuid")]
    parent_uuid: Option<String>,
    #[serde(default, rename = "logicalParentUuid")]
    logical_parent_uuid: Option<String>,
    #[serde(default, rename = "isSidechain")]
    is_sidechain: Option<bool>,
    #[serde(default, rename = "type")]
    kind: Option<Value>,
}

impl Link {
    /// The row before this one in the chain; a compact summary leads back through
    /// `logicalParentUuid`, every other row through `parentUuid`.
    fn parent(&self) -> Option<&str> {
        self.logical_parent_uuid
            .as_deref()
            .or(self.parent_uuid.as_deref())
    }

    /// Whether the row is one that the chain can end at: a `user`, `assistant`, `system` or
    /// `attachment` row. Other kinds, such as `progress`, stand outside the conversation.
    fn is_message_row(&self) -> bool {
        matches!(
            self.kind.as_ref().and_then(Value::as_str),
            Some("user" | "assistant" | "system" | "attachment")
        )
    }
}

/// What a transcript holds for `session/load`.
pub struct History {
    /// The records that count, in the order Claude Code wrote them, without the ends of turns.
    pub records: Vec<Record>,
    /// The bytes of the complete lines read; the live tailer starts there, so that nothing is
    /// shown twice and a last line without its newline waits for the tailer.
    pub offset: u64,
    /// How many lines could not be read and were left out.
    pub unreadable: usize,
    /// The reader that took these lines, for the live tailer to go on with.
    pub reader: Transcript,
}

/// Reads the history out of the bytes of a transcript file.
pub fn read(bytes: &[u8]) -> History {
    let (lines, offset) = complete_lines(bytes);
    let links: Vec<Option<Link>> = lines
        .iter()
        .map(|line| serde_json::from_slice(line).ok())
        .collect();
    let chain = chain(&links);
    let mut reader = Transcript::default();
    let mut records = Vec::new();
    let mut unreadable = 0usize;
    // `None` before the first message; then whether the message being read counts.
    let mut shown: Option<bool> = None;
    for (line, _) in lines.iter().zip(&links) {
        match reader.take(line) {
            Err(_) => unreadable += 1,
            Ok(None) | Ok(Some(Record::TurnEnd(_))) => {}
            Ok(Some(record)) => {
                let starts_message = match &record {
                    Record::User { uuid, .. } => Some(uuid),
                    Record::ToolResults {
                        uuid,
                        text: Some(_),
                        ..
                    } => Some(uuid),
                    _ => None,
                };
                let visible = match starts_message {
                    Some(uuid) => {
                        let counts = chain.contains(uuid);
                        shown = Some(counts);
                        counts
                    }
                    None => shown.unwrap_or_else(|| on_chain(&record, &chain)),
                };
                if visible {
                    records.push(record);
                }
            }
        }
    }
    History {
        records,
        offset,
        unreadable,
        reader,
    }
}

/// The lines that end with a newline, and the bytes they take.
fn complete_lines(bytes: &[u8]) -> (Vec<&[u8]>, u64) {
    let mut lines = Vec::new();
    let mut offset = 0usize;
    for line in bytes.split_inclusive(|byte| *byte == b'\n') {
        if !line.ends_with(b"\n") {
            break;
        }
        offset += line.len();
        lines.push(line);
    }
    (lines, offset as u64)
}

/// The identifiers of the rows on the chain from the last message row back.
fn chain(links: &[Option<Link>]) -> HashSet<String> {
    let mut parents: HashMap<&str, Option<&str>> = HashMap::new();
    let mut last: Option<&str> = None;
    for link in links.iter().flatten() {
        if link.is_sidechain == Some(true) {
            continue;
        }
        let Some(uuid) = link.uuid.as_deref() else {
            continue;
        };
        parents.insert(uuid, link.parent());
        if link.is_message_row() {
            last = Some(uuid);
        }
    }
    let mut on_chain = HashSet::new();
    let mut current = last;
    while let Some(uuid) = current {
        if !on_chain.insert(uuid.to_owned()) {
            break;
        }
        current = parents.get(uuid).copied().flatten();
    }
    on_chain
}

/// Whether the row of a record that starts no message is on the chain.
fn on_chain(record: &Record, chain: &HashSet<String>) -> bool {
    let uuid = match record {
        Record::User { uuid, .. }
        | Record::Assistant { uuid, .. }
        | Record::ToolResults { uuid, .. } => uuid,
        Record::TurnEnd(_) => return false,
    };
    chain.contains(uuid)
}
