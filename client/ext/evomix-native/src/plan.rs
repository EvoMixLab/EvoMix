//! Whether the Markdown of a plan shows everything that the plan says.

#[cfg(test)]
mod tests;

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use markdown::ParseOptions;
use markdown::mdast::{Code, Node, Table};

use crate::exact::{Exact, Role};

/// The parser needs minutes for a few thousand nested marks, and milliseconds for what people read.
const LONGEST_WAIT: Duration = Duration::from_secs(2);
/// A deep tree needs a call for each level when it is dropped. Memory counts only once it is used.
const STACK: usize = 256 << 20;
/// Each level moves a text to the right, until there is no room for it.
const DEEPEST: usize = 12;
/// More than this is no name of a language.
const LONGEST_LANGUAGE: usize = 16;
/// More columns have hardly any room for a word.
const MOST_COLUMNS: usize = 6;

/// Whether Markdown would hide a part of a plan, such as a comment or the end of a long table row.
/// `shown` is the plan with its marks.
pub fn hides_parts(plan: &str, shown: &Exact) -> bool {
    shown.has_marks || shown.original.is_none() || read(plan).unwrap_or(true)
}

/// Returns nothing if the parser takes too long, or if it panics, which it does for a few texts.
fn read(plan: &str) -> Option<bool> {
    let plan = plan.to_owned();
    let (sender, receiver) = mpsc::channel();
    let reader = thread::Builder::new().stack_size(STACK).spawn(move || {
        if let Ok(tree) = markdown::to_mdast(&plan, &options()) {
            // Nobody listens any more after the longest wait.
            let _ = sender.send(hides(&tree, 0));
        }
    });
    reader.ok()?;
    receiver.recv_timeout(LONGEST_WAIT).ok()
}

/// The same as those of `Markdown` in `ui/markdown.tsx`.
fn options() -> ParseOptions {
    ParseOptions {
        gfm_strikethrough_single_tilde: false,
        ..ParseOptions::gfm()
    }
}

fn hides(node: &Node, depth: usize) -> bool {
    let is_hidden = match node {
        Node::Definition(_) | Node::FootnoteDefinition(_) => true,
        Node::Image(_) | Node::ImageReference(_) => true,
        Node::Link(link) => link.title.is_some() || link.children.is_empty(),
        Node::Code(code) => has_words(code),
        Node::Table(table) => is_cut(table),
        // A character reference, such as "&zwj;", can stand for a character that nobody sees.
        Node::Text(text) => {
            has_tab(&text.value) || Exact::new(&text.value, Role::File, true).has_marks
        }
        Node::InlineCode(code) => has_tab(&code.value),
        _ => depth > DEEPEST,
    };
    let mut children = node.children().into_iter().flatten();
    is_hidden || children.any(|child| hides(child, depth + 1))
}

/// Whether there is more than a language behind the fence of a code block.
fn has_words(code: &Code) -> bool {
    let language = code.lang.as_deref().unwrap_or_default();
    code.meta.is_some() || language.len() > LONGEST_LANGUAGE
}

/// Whether there is no room for a table, or a row has more cells than the first one. The rest of them
/// does not show.
fn is_cut(table: &Table) -> bool {
    let width = |row: &Node| row.children().map_or(0, Vec::len);
    let most = table.children.first().map_or(0, width);
    most > MOST_COLUMNS || table.children.iter().any(|row| width(row) > most)
}

/// Far to the right, macOS draws a tab in a line of words as nothing. Code has lines of its own.
fn has_tab(text: &str) -> bool {
    text.contains('\t')
}
