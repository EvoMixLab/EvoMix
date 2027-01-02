//! Which Markdown shows everything that a plan says.

mod seen;
mod source;
#[cfg(test)]
mod tests;
mod words;

use std::collections::BTreeSet;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use nsh_base::text_view::{MarkdownOptions, Parser};

use crate::exact::Exact;
use source::Added;

/// Reading takes milliseconds for what people write, and minutes for a few thousand nested marks.
const LONGEST_WAIT: Duration = Duration::from_secs(2);
/// A deep tree needs a call for each level when it is dropped. Memory counts only once it is used.
const STACK: usize = 256 << 20;

/// The plan as Markdown that hides and changes nothing of it, or nothing if there is none. `shown` is
/// the plan with its marks.
pub fn readable(plan: &str, shown: &Exact) -> Option<String> {
    let is_whole = !shown.has_marks && shown.original.is_some();
    is_whole.then(|| within(plan, LONGEST_WAIT)).flatten()
}

/// Returns nothing if nsh fails or takes longer. Then only the waiting ends, and its thread goes on
/// until it has read the plan once.
fn within(plan: &str, longest: Duration) -> Option<String> {
    let plan = plan.to_owned();
    let (sender, receiver) = mpsc::channel();
    let end = Instant::now() + longest;
    let reader = thread::Builder::new().stack_size(STACK).spawn(move || {
        // Nobody listens any more after the longest wait.
        let _ = sender.send(complete(&plan, end));
    });
    reader.ok()?;
    receiver.recv_timeout(longest).ok()?
}

/// Puts a "\" in front of each sign that would go without a trace, and an empty line in front of each
/// line that would be a part of what stands above it. Both can bring out something else, so this goes
/// on until all of the plan shows.
fn complete(plan: &str, end: Instant) -> Option<String> {
    let mut added = BTreeSet::new();
    while Instant::now() < end {
        let markdown = with(plan, &added);
        let document = Parser::new().options(options()).markdown(&markdown);
        let Err(missing) = seen::shows_all(plan, &document) else {
            return Some(markdown);
        };
        let known = added.len();
        added.extend(missing);
        if added.len() == known {
            return None;
        }
    }
    None
}

/// Of several at one place, the empty line comes first.
fn with(plan: &str, added: &BTreeSet<Added>) -> String {
    let mut markdown = String::with_capacity(plan.len() + 2 * added.len());
    let mut begin = 0;
    for &(place, signs) in added {
        markdown.push_str(&plan[begin..place]);
        markdown.push_str(signs);
        begin = place;
    }
    markdown + &plan[begin..]
}

/// The same as for a plan in `ui/markdown.tsx`.
fn options() -> MarkdownOptions {
    MarkdownOptions {
        math: false,
        html: false,
        images: false,
        alerts: false,
        preserve_line_breaks: true,
        ..Default::default()
    }
}
