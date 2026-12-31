//! Short names for events and for what a conversation shows.

use evomix_protocol::{
    Content, Event, Mark, MessageId, News, Row, SessionEvent, ToolStatus, Transcript,
};

pub const WAITING: Option<Mark> = Some(Mark::Waiting);
pub const BLOCKED: Option<Mark> = Some(Mark::Blocked);

pub fn message(text: &str) -> Event {
    Event::Message {
        id: MessageId(text.to_owned()),
        text: text.to_owned(),
    }
}

pub fn text(piece: &str) -> Event {
    Event::Text(piece.to_owned())
}

pub fn started(id: &str, input: &str) -> Event {
    Event::ToolStarted {
        id: id.to_owned(),
        tool: "shell".to_owned(),
        input: input.to_owned(),
    }
}

pub fn finished(id: &str, failed: bool) -> Event {
    Event::ToolFinished {
        id: id.to_owned(),
        output: String::new(),
        failed,
    }
}

/// A hook has blocked the messages from the first of these numbers to the other.
pub fn blocked(first: u64, through: u64, reason: &str) -> Event {
    Event::Blocked {
        first,
        through,
        reason: reason.to_owned(),
    }
}

pub fn failed(reason: &str) -> Event {
    Event::Failed(reason.to_owned())
}

pub fn ended() -> Event {
    Event::Ended {
        status: "exit status: 3".to_owned(),
        errors: "out of memory".to_owned(),
    }
}

pub fn said(text: &str, mark: Option<Mark>) -> Content {
    Content::Message {
        id: MessageId(text.to_owned()),
        text: text.to_owned(),
        mark,
    }
}

pub fn answer(text: &str) -> Content {
    Content::Answer(text.to_owned())
}

/// A tool call, how it went, and the number of the event with its output.
pub fn tool(input: &str, status: ToolStatus, output: Option<u64>) -> Content {
    Content::Tool {
        tool: "shell".to_owned(),
        summary: input.to_owned(),
        status,
        output,
    }
}

pub fn problem(reason: &str) -> Content {
    Content::Problem(reason.to_owned())
}

pub fn has_ended() -> Content {
    Content::Ended {
        status: "exit status: 3".to_owned(),
        errors: "out of memory".to_owned(),
    }
}

/// Numbers events as the host does.
pub fn numbered(first: u64, events: &[Event]) -> Vec<SessionEvent> {
    let numbers = first..;
    let events = numbers.zip(events.iter().cloned());
    events
        .map(|(number, event)| SessionEvent { number, event })
        .collect()
}

/// What a conversation shows that is read at once.
pub fn rows(events: &[Event]) -> Vec<Content> {
    let rows = Transcript::default().earlier(numbered(1, events));
    rows.into_iter().map(|row| row.content).collect()
}

/// Changes rows on a screen as the news say.
pub fn show(rows: &mut Vec<Row>, news: News) {
    let mut rest = Some(news.text).filter(|text| !text.is_empty());
    for row in rows.iter_mut().rev() {
        match &mut row.content {
            Content::Answer(answer) => answer.push_str(&rest.take().unwrap_or_default()),
            Content::Message { mark, .. } => {
                let mut blocked = news.blocked.iter();
                if blocked.any(|(first, through)| (*first..=*through).contains(&row.number)) {
                    *mark = BLOCKED;
                } else if *mark == WAITING && Some(row.number) <= news.taken {
                    *mark = None;
                }
            }
            Content::Tool { status, output, .. } => {
                let mut ends = news.tools.iter();
                if let Some((_, end, event)) = ends.find(|(number, ..)| *number == row.number) {
                    (*status, *output) = (*end, *event);
                }
            }
            _ => {}
        }
    }
    assert_eq!(rest, None, "there is no answer that this can go on with");
    rows.extend(news.rows);
}
