//! The conversation a transcript holds, and what Claude Code has taken back from it.
//!
//! Claude Code keeps the rows of a message that was stopped early or rewound in the file, but
//! leaves them out of the chain that leads from the last row back through `parentUuid` (at a
//! summary through `logicalParentUuid`). A message counts, with everything up to the next
//! message, when its `user` row is on that chain.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;
use serde_json::Value;

use super::pasted::unwrap_pasted;
use super::transcript::{Record, Transcript};
use super::unreadable::without_half_characters;

/// The part of a row that places it in the chain of the conversation, and what tells whether a
/// row that cannot be read would have started a message.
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
    #[serde(default)]
    message: Option<Value>,
    #[serde(default, rename = "rowSource")]
    row_source: Option<String>,
    #[serde(default, rename = "isMeta")]
    is_meta: Option<bool>,
    #[serde(default, rename = "isCompactSummary")]
    is_compact_summary: Option<bool>,
    #[serde(default, rename = "interruptedMessageId")]
    interrupted_message_id: Option<String>,
    #[serde(default)]
    origin: Option<Value>,
}

impl Link {
    /// The row before this one in the chain: a row that names a `logicalParentUuid` (a compact
    /// summary) leads back through it, every other row through `parentUuid`.
    fn parent(&self) -> Option<&str> {
        self.logical_parent_uuid
            .as_deref()
            .or(self.parent_uuid.as_deref())
    }

    /// Whether the chain can start at the row: a `user`, `assistant`, `system` or `attachment`
    /// row. Other kinds, such as `progress`, stand outside the conversation and are passed over.
    fn is_message_row(&self) -> bool {
        matches!(
            self.kind.as_ref().and_then(Value::as_str),
            Some("user" | "assistant" | "system" | "attachment")
        )
    }

    /// Whether a readable row with these fields would start a message, so that the rows after it
    /// belong to that message: a `user` row of the person that carries text.
    fn starts_message(&self) -> bool {
        if self.is_sidechain == Some(true) || !self.is_kind("user") || !self.is_person() {
            return false;
        }
        match self
            .message
            .as_ref()
            .and_then(|message| message.get("content"))
        {
            Some(Value::String(text)) => !unwrap_pasted(text).is_empty(),
            Some(Value::Array(blocks)) => blocks.iter().any(|block| {
                !matches!(
                    block.get("type").and_then(Value::as_str),
                    Some(kind)
                        if kind == "redacted_thinking"
                            || kind == "tool_result"
                            || kind.ends_with("_tool_result")
                )
            }),
            _ => false,
        }
    }

    /// The rule of the reader: what the person wrote, not text Claude Code put in the conversation.
    fn is_person(&self) -> bool {
        self.interrupted_message_id.is_none()
            && self.row_source.is_none()
            && self.is_meta != Some(true)
            && self.is_compact_summary != Some(true)
            && self
                .origin
                .as_ref()
                .is_none_or(|origin| origin.get("kind").and_then(Value::as_str) == Some("human"))
    }

    fn is_kind(&self, kind: &str) -> bool {
        self.kind.as_ref().and_then(Value::as_str) == Some(kind)
    }
}

/// The rows of the conversation that count, and the identifiers the file names.
struct Chain {
    /// The rows on the chain from the last message row back.
    on_chain: HashSet<String>,
    /// Every uuid the file names: the rows it holds and the damaged rows the chain passed.
    named: HashSet<String>,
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
    let links: Vec<Option<Link>> = lines.iter().map(|line| parse_link(line)).collect();
    let chain = chain(&links);
    let mut reader = Transcript::default();
    let mut records = Vec::new();
    let mut unreadable = 0usize;
    // `None` before the first message; then whether the message being read counts.
    let mut shown: Option<bool> = None;
    // Rows that hang off a line that cannot be read and that the chain never passed.
    let mut detached: HashSet<String> = HashSet::new();
    for (line, link) in lines.iter().zip(&links) {
        let row_detached = detached_row(link.as_ref(), &chain, &detached);
        if row_detached && let Some(uuid) = link.as_ref().and_then(|link| link.uuid.as_deref()) {
            detached.insert(uuid.to_owned());
        }
        match reader.take(line) {
            Err(_) => {
                unreadable += 1;
                if let Some(link) = link {
                    unreadable_message(link, &chain, &mut shown);
                }
            }
            Ok(None) | Ok(Some(Record::TurnEnd(_))) | Ok(Some(Record::FailedMcpServers(_))) => {}
            Ok(Some(record)) => {
                if counts(&record, row_detached, &chain, &mut shown) {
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

/// Whether `record` counts, and whether the message it belongs to counts. A message starts at a
/// row that yields what the person wrote and counts when its `user` row is on the chain. A row
/// that starts none belongs to the message before it, unless it hangs off a line that cannot be
/// read and that the chain never passed: then it is hidden with that line, and so are the rows
/// that hang off it. A row on the chain itself still counts, so what came after the rewind stays.
fn counts(record: &Record, detached: bool, chain: &Chain, shown: &mut Option<bool>) -> bool {
    let starts_message = match record {
        Record::User { uuid, .. } | Record::Prompt { uuid } => Some(uuid),
        Record::ToolResults {
            uuid,
            text: Some(_),
            ..
        } => Some(uuid),
        _ => None,
    };
    match starts_message {
        Some(uuid) => {
            let counts = chain.on_chain.contains(uuid);
            *shown = Some(counts);
            counts
        }
        None => (!detached && *shown == Some(true)) || on_chain(record, chain),
    }
}

/// Whether the row hangs off a line that cannot be read and that the chain never passed. Such a
/// row is hidden with that line, and the rows that hang off it as well.
fn detached_row(link: Option<&Link>, chain: &Chain, detached: &HashSet<String>) -> bool {
    let Some(parent) = link.and_then(Link::parent) else {
        return false;
    };
    !chain.named.contains(parent) || detached.contains(parent)
}

/// The link of a line; a character Claude Code cut in half is repaired the way the reader
/// repairs it, so that a row it can read keeps its place in the chain.
fn parse_link(line: &[u8]) -> Option<Link> {
    if let Ok(link) = serde_json::from_slice(line) {
        return Some(link);
    }
    let text = String::from_utf8_lossy(line);
    serde_json::from_str(&without_half_characters(&text)).ok()
}

/// A row that could not be read still says whether its message counts, when a readable row like
/// it would have started a message: the state is whether the row is on the chain.
fn unreadable_message(link: &Link, chain: &Chain, shown: &mut Option<bool>) {
    if link.starts_message()
        && let Some(uuid) = link.uuid.as_deref()
    {
        *shown = Some(chain.on_chain.contains(uuid));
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

/// The identifiers of the rows on the chain from the last message row back. A parent that is
/// not in the file is a line that could not be read: the chain cannot be followed past it, and
/// nothing before it is taken back, because nothing says which messages there were taken back.
fn chain(links: &[Option<Link>]) -> Chain {
    // Each row's parent and its place among the rows, and every row in the file's order.
    let mut parents: HashMap<&str, (Option<&str>, usize)> = HashMap::new();
    let mut rows: Vec<&str> = Vec::new();
    let mut named: HashSet<String> = HashSet::new();
    let mut last: Option<&str> = None;
    for link in links.iter().flatten() {
        if link.is_sidechain == Some(true) {
            continue;
        }
        let Some(uuid) = link.uuid.as_deref() else {
            continue;
        };
        parents.insert(uuid, (link.parent(), rows.len()));
        rows.push(uuid);
        named.insert(uuid.to_owned());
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
        let Some(&(parent, position)) = parents.get(uuid) else {
            break;
        };
        current = match parent {
            None => None,
            Some(parent) if parents.contains_key(parent) => Some(parent),
            Some(parent) => {
                // The line of the parent could not be read: nothing before the child is taken
                // back.
                named.insert(parent.to_owned());
                let earlier = rows[..position].iter().map(|row| (*row).to_owned());
                on_chain.extend(earlier);
                None
            }
        };
    }
    Chain { on_chain, named }
}

/// Whether the row of a record that starts no message is on the chain.
fn on_chain(record: &Record, chain: &Chain) -> bool {
    let uuid = match record {
        Record::User { uuid, .. }
        | Record::Prompt { uuid }
        | Record::Assistant { uuid, .. }
        | Record::ToolResults { uuid, .. } => uuid,
        Record::TurnEnd(_) | Record::FailedMcpServers(_) => return false,
    };
    chain.on_chain.contains(uuid)
}
