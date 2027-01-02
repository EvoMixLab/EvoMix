//! Whether the Markdown of a plan shows everything that the plan says.

mod source;
#[cfg(test)]
mod tests;
mod words;

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use nsh_base::text_view::{MarkdownOptions, Parser};

use crate::exact::Exact;

/// Reading takes milliseconds for what people write, and minutes for a few thousand nested marks.
const LONGEST_WAIT: Duration = Duration::from_secs(2);
/// A deep tree needs a call for each level when it is dropped. Memory counts only once it is used.
const STACK: usize = 256 << 20;

/// Whether Markdown would hide or change a part of a plan, such as a comment or the stars of a path.
/// `shown` is the plan with its marks.
pub fn hides_parts(plan: &str, shown: &Exact) -> bool {
    shown.has_marks || shown.original.is_none() || !is_shown(plan, LONGEST_WAIT).unwrap_or(false)
}

/// Returns nothing if nsh fails or takes longer. Then only the waiting ends, and its thread goes on.
fn is_shown(plan: &str, longest: Duration) -> Option<bool> {
    let plan = plan.to_owned();
    let (sender, receiver) = mpsc::channel();
    let reader = thread::Builder::new().stack_size(STACK).spawn(move || {
        let document = Parser::new().options(options()).markdown(&plan);
        // Nobody listens any more after the longest wait.
        let _ = sender.send(source::shows_all(&plan, &document));
    });
    reader.ok()?;
    receiver.recv_timeout(longest).ok()
}

/// The same as for a plan in `ui/markdown.tsx`.
fn options() -> MarkdownOptions {
    MarkdownOptions {
        math: false,
        html: false,
        images: false,
        alerts: false,
        ..Default::default()
    }
}
