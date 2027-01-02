//! Texts that a person has to see as they are, for TypeScript.

#[cfg(test)]
mod tests;

use std::ops::Range;

use nsh_core::prelude::*;

use crate::visible::{self, Layout, Purpose};

/// A longer text shows only its beginning and its end.
const MOST: usize = 64 * 1024;
/// So much shows before and after the gap.
const SHOWN: usize = 8 * 1024;
/// A mark counts for the length of a text as if it had this many bytes. Most marks have about so many.
const MARK: usize = 16;
/// More empty lines in a row get a mark.
const MOST_EMPTY_LINES: usize = 3;
/// More blanks in a row get a mark.
const MOST_BLANKS: usize = 16;
const BLANKS: [char; 2] = [' ', '\t'];

/// A text of an agent as people have to see it. If something is missing, it is between `pieces` and
/// `end`.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Exact {
    /// All of it, or what comes before the gap.
    pub pieces: Vec<Piece>,
    /// What comes after the gap.
    pub end: Vec<Piece>,
    /// The length of the gap in bytes, or 0.
    pub missing: f64,
    /// Whether it has characters that nobody would see, also in the gap.
    pub has_marks: bool,
    /// How many lines it has.
    pub lines: f64,
    /// The text itself, if nothing is missing.
    #[prop(nullable)]
    pub original: Option<String>,
}

/// A part of a text, or a mark for what nobody would see.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Piece {
    /// What it is.
    pub kind: PieceKind,
    /// The part, or the name of a hidden character, such as "U+202E".
    pub text: String,
    /// How many characters or lines a mark stands for.
    pub count: f64,
}

/// What a piece of a text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum PieceKind {
    /// What people see as it is.
    Text,
    /// A character that nobody would see, once or several times in a row.
    Character,
    /// The Return key in an input, once or several times in a row.
    Return,
    /// The Tab key in an input, once or several times in a row.
    Tab,
    /// The space bar in an input, with nothing to see beside it.
    Space,
    /// Empty lines. Blanks can be in them.
    EmptyLines,
    /// Normal blanks in a row.
    Spaces,
    /// Tabs in a row.
    Tabs,
    /// Normal blanks and tabs in a row.
    Blanks,
}

/// What a text is for the person who reads it. It decides what stays as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// What the person allows, such as a command.
    Allowed,
    /// What an agent types into a program. Each key shows, because the program acts on it.
    Typed,
    /// A name, a path or an address. It has one line.
    Name,
    /// What an agent says.
    Words,
    /// A file or a plan. The empty room in it belongs to it.
    File,
}

impl Exact {
    /// With `whole`, nothing is missing, however long it is.
    pub fn new(text: &str, role: Role, whole: bool) -> Self {
        let parts = parts(text, role);
        let has_marks = parts.iter().any(|part| part.kind == PieceKind::Character);
        let length: usize = parts.iter().map(Part::length).sum();
        let (pieces, end) = if whole || length <= MOST {
            (parts, Vec::new())
        } else {
            both_ends(&parts)
        };
        let shown = pieces.iter().chain(&end).map(|part| part.source.len());
        let missing = text.len() - shown.sum::<usize>();
        Self {
            pieces: pieces.iter().map(Part::piece).collect(),
            end: end.iter().map(Part::piece).collect(),
            missing: missing as f64,
            has_marks,
            lines: text.lines().count() as f64,
            original: (missing == 0).then(|| text.to_owned()),
        }
    }
}

/// A part of a text with what stands there.
#[derive(Clone, Copy)]
struct Part<'text> {
    kind: PieceKind,
    source: &'text str,
    count: usize,
}

impl<'text> Part<'text> {
    fn text(source: &'text str) -> Self {
        Self {
            kind: PieceKind::Text,
            source,
            count: 1,
        }
    }

    /// One key, pressed so many times.
    fn keys(kind: PieceKind, source: &'text str) -> Self {
        Self {
            kind,
            source,
            count: source.len(),
        }
    }

    fn length(&self) -> usize {
        match self.kind {
            PieceKind::Text => self.source.len(),
            _ => MARK,
        }
    }

    fn piece(&self) -> Piece {
        let text = match self.kind {
            PieceKind::Text => self.source.to_owned(),
            PieceKind::Character => {
                let name = |character| format!("U+{:04X}", u32::from(character));
                self.source.chars().next().map(name).unwrap_or_default()
            }
            _ => String::new(),
        };
        Piece {
            kind: self.kind,
            text,
            count: self.count as f64,
        }
    }
}

fn parts(text: &str, role: Role) -> Vec<Part<'_>> {
    let (purpose, layout) = match role {
        Role::Allowed | Role::Typed => (Purpose::Allowing, Layout::SeveralLines),
        Role::Name => (Purpose::Allowing, Layout::OneLine),
        Role::Words | Role::File => (Purpose::Reading, Layout::SeveralLines),
    };
    let mut parts = Vec::new();
    let mut at = 0;
    for piece in visible::pieces(text, purpose, layout) {
        let start = at;
        match piece {
            visible::Piece::Hidden { character, count } => {
                at += character.len_utf8() * count;
                parts.push(Part {
                    kind: PieceKind::Character,
                    source: &text[start..at],
                    count,
                });
            }
            visible::Piece::Seen(seen) => {
                at += seen.len();
                match role {
                    Role::File => parts.push(Part::text(seen)),
                    Role::Typed => add_keys(&mut parts, seen),
                    _ => add_lines(&mut parts, seen, start == 0, at == text.len()),
                }
            }
        }
    }
    parts
}

/// Adds what people see, with a mark for many empty lines. Where a mark stands before or after it,
/// its first or its last line goes on there, and is not empty.
fn add_lines<'text>(parts: &mut Vec<Part<'text>>, seen: &'text str, begins: bool, ends: bool) {
    let mut next = 0;
    let lines = seen.split('\n').map(|line| {
        let start = next;
        next += line.len() + 1;
        start..start + line.len()
    });
    let is_empty = |line: &Range<usize>| {
        // A line break at the end of the text begins no line.
        let is_ended = line.end < seen.len() || (ends && !line.is_empty());
        let is_whole = (begins || line.start > 0) && is_ended;
        is_whole && seen[line.clone()].trim_matches(BLANKS).is_empty()
    };
    let lines: Vec<Range<usize>> = lines.collect();
    let mut done = 0;
    for group in lines.chunk_by(|line, next| is_empty(line) && is_empty(next)) {
        let (true, [first, .., last]) = (group.len() > MOST_EMPTY_LINES, group) else {
            continue;
        };
        add_blanks(parts, &seen[done..first.start]);
        parts.push(Part {
            kind: PieceKind::EmptyLines,
            source: &seen[first.start..last.end],
            count: group.len(),
        });
        done = last.end;
    }
    add_blanks(parts, &seen[done..]);
}

/// Adds what somebody would type, with a mark for each key that leaves nothing to see.
fn add_keys<'text>(parts: &mut Vec<Part<'text>>, seen: &'text str) {
    let key = |byte: u8| match byte {
        b'\n' => Some(PieceKind::Return),
        b'\t' => Some(PieceKind::Tab),
        _ => None,
    };
    let mut at = 0;
    for run in seen
        .as_bytes()
        .chunk_by(|byte, next| key(*byte) == key(*next))
    {
        let source = &seen[at..at + run.len()];
        at += run.len();
        if let Some(kind) = key(run[0]) {
            parts.push(Part::keys(kind, source));
            continue;
        }
        // Nobody sees the spaces at the end.
        let (words, spaces) = source.split_at(source.trim_end_matches(' ').len());
        add_blanks(parts, words);
        if !spaces.is_empty() {
            parts.push(Part::keys(PieceKind::Space, spaces));
        }
    }
}

/// Adds lines, with a mark for many blanks in one of them.
fn add_blanks<'text>(parts: &mut Vec<Part<'text>>, lines: &'text str) {
    let is_blank = |byte: u8| BLANKS.contains(&char::from(byte));
    let (mut done, mut at) = (0, 0);
    for run in lines
        .as_bytes()
        .chunk_by(|byte, next| is_blank(*byte) == is_blank(*next))
    {
        let start = at;
        at += run.len();
        if run.len() <= MOST_BLANKS || !is_blank(run[0]) {
            continue;
        }
        if done < start {
            parts.push(Part::text(&lines[done..start]));
        }
        let kind = match (run.contains(&b' '), run.contains(&b'\t')) {
            (true, true) => PieceKind::Blanks,
            (true, false) => PieceKind::Spaces,
            (false, _) => PieceKind::Tabs,
        };
        parts.push(Part {
            kind,
            source: &lines[start..at],
            count: run.len(),
        });
        done = at;
    }
    if done < lines.len() {
        parts.push(Part::text(&lines[done..]));
    }
}

/// What shows before the gap, and what shows after it.
fn both_ends<'text>(parts: &[Part<'text>]) -> (Vec<Part<'text>>, Vec<Part<'text>>) {
    let before = |text: &'text str, most| &text[..text.floor_char_boundary(most)];
    let after = |text: &'text str, most| &text[text.ceil_char_boundary(text.len() - most)..];
    let mut end = fitting(parts.iter().rev(), after);
    end.reverse();
    (fitting(parts.iter(), before), end)
}

/// The first of these parts. Of a text that does not fit, `cut` gives as many bytes as there is room.
fn fitting<'parts, 'text: 'parts>(
    parts: impl Iterator<Item = &'parts Part<'text>>,
    cut: impl Fn(&'text str, usize) -> &'text str,
) -> Vec<Part<'text>> {
    let mut room = SHOWN;
    let mut shown = Vec::new();
    for part in parts {
        if part.length() <= room {
            room -= part.length();
            shown.push(*part);
            continue;
        }
        if part.kind == PieceKind::Text {
            shown.push(Part::text(cut(part.source, room)));
        }
        break;
    }
    shown.retain(|part| !part.source.is_empty());
    shown
}
