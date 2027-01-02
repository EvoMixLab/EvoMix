#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::Duration;

use evomix_host::{Event, SessionEvent, SessionId, StoreError};
use evomix_protocol::{self as protocol, Transcript};
use nsh_core::prelude::*;
use tokio::sync::{Mutex, SetOnce};

use crate::background::until_stopped;
use crate::host::ask;
use crate::plain::plain;
use crate::problem::{Problem, ProblemCode};
use crate::rows::{News, Part, Row, ToolText};

/// The least number of rows in a part, if there are not many more events than rows.
const FEW_ROWS: usize = 30;
const MANY_EVENTS: usize = 10_000;
/// Between two changes of the screen.
const PAUSE: Duration = Duration::from_millis(33);
/// The most bytes that show before and after the gap in a long text.
const SHOWN: usize = 8 * 1024;

/// One open conversation.
#[class]
pub struct Conversation {
    session: SessionId,
    reader: Arc<Reader>,
}

#[class]
impl Conversation {
    /// The conversation of this session. Nothing of it is read yet.
    pub fn new(session: String) -> Self {
        Self {
            session: SessionId(session),
            reader: Arc::default(),
        }
    }

    /// The rows before those that are known. The first call gives the end of the conversation.
    pub async fn earlier(this: Instance<Conversation>) -> Part {
        let (session, reader) = this.with(Self::parts);
        let part = ask(|host| async move {
            let read = |number| host.events_before(&session, number);
            let copy_of = |attachment: &protocol::Attachment| host.copy_of(attachment);
            Ok::<_, Problem>(reader.earlier(read, copy_of).await)
        });
        part.await.unwrap_or_else(|problem| Part {
            rows: Vec::new(),
            more: true,
            problem: Some(problem),
        })
    }

    /// Tells what happens after the first `earlier`, and waits for it. After news with a problem it
    /// ends.
    pub fn follow(&self, #[args(news)] listener: Callback<News>, cx: CallCx<'_>) -> Stop {
        let (session, reader) = self.parts();
        until_stopped(tell_news(session, reader, listener), cx)
    }

    /// The input or output of a tool that is in this event. Without `whole`, a long one has a gap.
    pub async fn tool_text(this: Instance<Conversation>, event: f64, whole: bool) -> ToolText {
        let (session, _) = this.with(Self::parts);
        let text = ask(move |host| async move {
            match host
                .event(&session, event as u64)
                .await?
                .map(|stored| stored.event)
            {
                Some(Event::ToolStarted { input, .. }) => Ok(cut(plain(&input), whole)),
                Some(Event::ToolFinished { output, .. }) => Ok(cut(plain(&output), whole)),
                _ => {
                    let reason = format!("event {event} is not about a tool");
                    Err(Problem::new(ProblemCode::Database, None, Some(reason)))
                }
            }
        });
        text.await.unwrap_or_else(|problem| ToolText {
            problem: Some(problem),
            ..ToolText::default()
        })
    }

    fn parts(&self) -> (SessionId, Arc<Reader>) {
        (self.session.clone(), self.reader.clone())
    }
}

/// Ends when the screen that listens is gone.
async fn tell_news(session: SessionId, reader: Arc<Reader>, listener: Callback<News>) {
    loop {
        let (session, reader) = (session.clone(), reader.clone());
        let news = ask(|host| async move {
            let read = |number| host.events_after(&session, number);
            let copy_of = |attachment: &protocol::Attachment| host.copy_of(attachment);
            reader.later(read, copy_of).await
        });
        let news = news.await.unwrap_or_else(News::from);
        let is_over = news.problem.is_some();
        // What happens meanwhile waits until the screen has taken this.
        if listener.call_async(news).await.is_err() || is_over {
            return;
        }
        timer(PAUSE).await;
    }
}

/// Turns events into rows, wherever they come from.
#[derive(Default)]
struct Reader {
    known: Mutex<Known>,
    /// Set as soon as the end of the conversation has been read.
    has_end: SetOnce<()>,
}

struct Known {
    transcript: Transcript,
    /// The number of the first event that was read. Those before it are missing.
    first: u64,
    last: u64,
}

impl Default for Known {
    fn default() -> Self {
        Self {
            transcript: Transcript::new(),
            first: u64::MAX,
            last: 0,
        }
    }
}

impl Reader {
    /// `read` gives the last events before a number, and `copy_of` where the copy of an attachment is.
    async fn earlier<F, R, C>(&self, read: F, copy_of: C) -> Part
    where
        F: Fn(u64) -> R,
        R: Future<Output = Result<Vec<SessionEvent>, StoreError>>,
        C: Fn(&protocol::Attachment) -> Option<String>,
    {
        let mut known = self.known.lock().await;
        let (mut rows, mut count) = (Vec::new(), 0);
        let mut problem = None;
        // Without any row, this is an answer whose beginning is still missing.
        while known.first > 1 && (rows.is_empty() || rows.len() < FEW_ROWS && count < MANY_EVENTS) {
            let events = match read(known.first).await {
                Ok(events) => events,
                Err(failure) => {
                    // The rows so far count as told, so they must not be lost.
                    problem = Some(failure.into());
                    break;
                }
            };
            count += events.len();
            known.last = events
                .last()
                .map_or(0, |event| event.number)
                .max(known.last);
            known.first = events.first().map_or(1, |event| event.number);
            let mut before = known.transcript.earlier(events);
            before.append(&mut rows);
            rows = before;
            // It fails when this is not the first part.
            let _ = self.has_end.set(());
        }
        Part {
            rows: rows
                .into_iter()
                .map(|row| Row::from_protocol(row, &copy_of))
                .collect(),
            more: known.first > 1,
            problem,
        }
    }

    /// Waits for events that change something. `read` waits for the events after a number.
    async fn later<F, R, C>(&self, read: F, copy_of: C) -> Result<News, StoreError>
    where
        F: Fn(u64) -> R,
        R: Future<Output = Result<Vec<SessionEvent>, StoreError>>,
        C: Fn(&protocol::Attachment) -> Option<String>,
    {
        self.has_end.wait().await;
        loop {
            let last = self.known.lock().await.last;
            let events = read(last).await?;
            let mut known = self.known.lock().await;
            if known.last != last {
                // Another listener has got them.
                continue;
            }
            known.last = events.last().map_or(last, |event| event.number);
            let news = known.transcript.later(events);
            if news != protocol::News::default() {
                return Ok(News::from_protocol(news, &copy_of));
            }
        }
    }
}

/// A text for the screen, or the whole one for the clipboard.
fn cut(mut text: String, whole: bool) -> ToolText {
    let (mut end, mut missing) = (String::new(), 0);
    if !whole {
        text.truncate(text.trim_end().len());
    }
    if !whole && text.len() > 2 * SHOWN {
        end = text.split_off(text.ceil_char_boundary(text.len() - SHOWN));
        let gap = text.floor_char_boundary(SHOWN);
        missing = text.len() - gap;
        text.truncate(gap);
    }
    ToolText {
        text,
        end,
        missing: missing as f64,
        problem: None,
    }
}
