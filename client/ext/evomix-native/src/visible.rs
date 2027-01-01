//! Finds what nobody can see in a text, so that it cannot look different from what it is.

mod emoji;
#[cfg(test)]
mod tests;

use emoji::{JOINER, is_lost_color, leading_emoji};
use icu_normalizer::properties::CanonicalCompositionBorrowed;
use icu_properties::props::{
    DefaultIgnorableCodePoint, GeneralCategory, GeneralCategoryGroup, PrependedConcatenationMark,
};
use icu_properties::{CodePointMapData, CodePointSetData};

/// They change a kana into another letter. Behind a Korean letter, macOS draws nothing for them.
const VOICE_MARK: char = '\u{3099}';
const HALF_VOICE_MARK: char = '\u{309a}';

/// What a text is for decides which characters stay as they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// Files, differences and plans, also while a person decides whether to allow them. What words
    /// need stays: joiners in Arabic and in the scripts of India, and the wide blank beside Chinese,
    /// Japanese and Korean characters. The line ends of Windows stay, too.
    Reading,
    /// Exact text that a person allows, such as commands and paths, and names. All of these get a
    /// mark.
    Allowing,
}

/// How the view shows the text decides which line breaks stay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Such as a name, a title, a button or a notification. No line break stays, and a tab gets a
    /// mark.
    OneLine,
    /// Only a line feed stays, or CR LF if a person reads the text and all of its lines end so.
    /// Tabs stay, too.
    SeveralLines,
}

/// A part of a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece<'text> {
    Seen(&'text str),
    /// The same character, this many times in a row. The app writes the mark, because the words and
    /// digits in it depend on the language of the person.
    Hidden {
        character: char,
        count: usize,
    },
}

/// Splits a text where something cannot be seen. The parts of an emoji or of a Japanese letter
/// stay, and so do normal blanks. A tab stays in several lines only.
pub fn pieces(text: &str, purpose: Purpose, layout: Layout) -> Vec<Piece<'_>> {
    let line_ends = line_ends(text, purpose, layout);
    let mut pieces = Vec::new();
    let (mut seen, mut at) = (0, 0);
    while let Some(character) = text[at..].chars().next() {
        let (before, after) = (&text[seen..at], &text[at + character.len_utf8()..]);
        let prefix = &text[..at];
        if line_ends.contains(&character)
            || !is_hidden_between(before, prefix, character, after, layout)
        {
            at += leading_emoji(&text[at..]).max(character.len_utf8());
            continue;
        }
        // The same character several times in a row is one mark with its count (item 8.1).
        let after = if is_hidden_between("", prefix, character, after, layout) {
            after.trim_start_matches(character)
        } else {
            after
        };
        let end = text.len() - after.len();
        let count = (end - at) / character.len_utf8();
        if purpose == Purpose::Allowing || !is_needed(character, count, before, after) {
            if seen < at {
                pieces.push(Piece::Seen(before));
            }
            pieces.push(Piece::Hidden { character, count });
            seen = end;
        }
        at = end;
    }
    if seen < text.len() {
        pieces.push(Piece::Seen(&text[seen..]));
    }
    pieces
}

/// The characters at the ends of lines that stay in this view.
fn line_ends(text: &str, purpose: Purpose, layout: Layout) -> &'static [char] {
    match (layout, purpose) {
        (Layout::OneLine, _) => &[],
        (Layout::SeveralLines, Purpose::Reading) if is_from_windows(text) => &['\r', '\n'],
        (Layout::SeveralLines, _) => &['\n'],
    }
}

/// Whether every line feed and every carriage return belongs to a CR LF.
fn is_from_windows(text: &str) -> bool {
    let mut lines = text.split("\r\n");
    lines.all(|line| !line.contains(['\r', '\n']))
}

fn category(character: char) -> GeneralCategory {
    CodePointMapData::<GeneralCategory>::new().get(character)
}

/// Whether nobody can see a character between a visible text and the rest of it. `before` stops at
/// the last mark, while `prefix` is the whole text before the character.
fn is_hidden_between(
    before: &str,
    prefix: &str,
    character: char,
    after: &str,
    layout: Layout,
) -> bool {
    let last = before.chars().next_back();
    match character {
        // A tab in one line has a width that depends on where it stands, so it gets a mark.
        '\t' => layout == Layout::OneLine,
        VOICE_MARK | HALF_VOICE_MARK => {
            let is_letter = last.is_some_and(|kana| is_one_letter(kana, character));
            // In front of another mark, a voice mark is lost in the Korean font of macOS (item 5.2).
            !is_letter || after.starts_with(is_combining)
        }
        // It would sit on the mark or on the sign in front of the text.
        _ if is_combining(character) && matches!(last, None | Some('\n')) => true,
        _ => is_hidden(character) || is_lost_color(prefix, character, after),
    }
}

fn is_hidden(character: char) -> bool {
    match character {
        ' ' | '\t' => false,
        // macOS draws the logo of Apple for this private character.
        '\u{f8ff}' => false,
        // Unicode calls these symbols, letters and marks, but they are empty.
        '\u{2800}' | '\u{fffc}' | '\u{11d45}' | '\u{11d97}' | '\u{13441}' | '\u{13442}'
        | '\u{16fe4}' | '\u{1d159}' => true,
        // These are empty in fonts of macOS.
        VOICE_MARK | HALF_VOICE_MARK | '\u{fa2e}' | '\u{fa2f}' => true,
        _ => match category(character) {
            // Some signs that enclose the digits behind them are formats, too.
            GeneralCategory::Format => {
                !CodePointSetData::new::<PrependedConcatenationMark>().contains(character)
            }
            GeneralCategory::Control
            | GeneralCategory::SpaceSeparator
            | GeneralCategory::LineSeparator
            | GeneralCategory::ParagraphSeparator => true,
            // macOS draws most of them as the same box, and some as nothing.
            GeneralCategory::PrivateUse | GeneralCategory::Unassigned => true,
            _ => CodePointSetData::new::<DefaultIgnorableCodePoint>().contains(character),
        },
    }
}

/// Whether words need so many of a hidden character between these visible parts of the text.
fn is_needed(character: char, count: usize, before: &str, after: &str) -> bool {
    let next = after.chars().next();
    match character {
        '\u{200c}' | JOINER => {
            let beside = [before.chars().next_back(), next];
            count == 1 && beside.iter().all(|next| next.is_some_and(can_join))
        }
        '\u{3000}' => {
            let letters = before.trim_end_matches([VOICE_MARK, HALF_VOICE_MARK]);
            let beside = [letters.chars().next_back(), next];
            beside.iter().any(|next| next.is_some_and(is_east_asian))
        }
        _ => false,
    }
}

/// Letters and marks from Arabic to the scripts of India.
fn can_join(character: char) -> bool {
    let is_letter = GeneralCategoryGroup::Letter.contains(category(character));
    (is_letter || is_combining(character)) && matches!(character, '\u{600}'..='\u{dff}')
}

fn is_combining(character: char) -> bool {
    GeneralCategoryGroup::Mark.contains(category(character))
}

/// Whether a kana and a voice mark are one letter, such as が.
fn is_one_letter(kana: char, mark: char) -> bool {
    match CanonicalCompositionBorrowed::new().compose(kana, mark) {
        // If Korean stands before Japanese and Chinese in the languages of a Mac, their mark is lost.
        None | Some('\u{3094}' | '\u{30f7}'..='\u{30fa}') => false,
        Some(_) => true,
    }
}

/// Chinese, Japanese and Korean characters.
fn is_east_asian(character: char) -> bool {
    let is_in_a_block = matches!(
        character,
        '\u{1100}'..='\u{11ff}'
            | '\u{2e80}'..='\u{2fdf}'
            | '\u{3001}'..='\u{9fff}'
            | '\u{a960}'..='\u{a97f}'
            | '\u{ac00}'..='\u{d7ff}'
            | '\u{f900}'..='\u{faff}'
            | '\u{fe30}'..='\u{fe4f}'
            | '\u{ff01}'..='\u{ffdc}'
            | '\u{1b000}'..='\u{1b2ff}'
            | '\u{20000}'..='\u{3ffff}'
    );
    is_in_a_block && !is_hidden(character)
}
