//! Short names for events and for what a conversation shows.

use evomix_protocol::{
    About, Action, Answer, Approval, Attachment, Choice, Content, Event, Input, Limits, Mark,
    MessageId, News, Outcome, Question, Refusals, Request, RequestLine, Row, SessionEvent,
    ToolStatus, Topic, Transcript, Value, Why,
};

pub const WAITING: Option<Mark> = Some(Mark::Waiting);
pub const BLOCKED: Option<Mark> = Some(Mark::Blocked);

pub fn message(text: &str) -> Event {
    message_with(text, Vec::new())
}

pub fn message_with(text: &str, attachments: Vec<Attachment>) -> Event {
    Event::Message {
        id: MessageId(text.to_owned()),
        text: text.to_owned(),
        attachments,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asker {
    Agent,
    Subagent,
    /// An MCP server that asks the person to do something on a web page.
    Server,
    /// An MCP server that asks with a form.
    Form,
    /// An approval to run a tool of an MCP server.
    McpTool,
}

/// The one question of the forms here, with one choice.
fn form_questions() -> Vec<Question> {
    let option = Choice {
        label: "One".to_owned(),
        about: None,
        preview: None,
    };
    let input = Input::Choice {
        options: vec![option],
        several: false,
        own_text: false,
        limits: Limits::default(),
        preset: Vec::new(),
    };
    vec![Question {
        title: None,
        text: "Which?".to_owned(),
        is_needed: false,
        input,
    }]
}

/// A request for this tool call, or for none.
pub fn asked(id: &str, call: Option<&str>, asker: Asker) -> Event {
    let about = match asker {
        Asker::Server => About::Page {
            server: "github".to_owned(),
            message: String::new(),
            address: String::new(),
        },
        Asker::Form => About::Questions {
            server: Some("github".to_owned()),
            message: None,
            questions: form_questions(),
        },
        Asker::McpTool => About::Approval(Approval {
            action: Action::Tool {
                server: Some("github".to_owned()),
                name: "create_issue".to_owned(),
                about: None,
                input: Vec::new(),
            },
            details: Vec::new(),
            grants: Vec::new(),
            only_subagent: false,
        }),
        Asker::Agent | Asker::Subagent => About::Terminal,
    };
    let request = Request {
        subagent: (asker == Asker::Subagent).then(|| "Explore".to_owned()),
        call: call.map(ToOwned::to_owned),
        reason: None,
        refusals: Refusals::default(),
        about,
    };
    Event::Asked {
        id: id.to_owned(),
        request: Box::new(request),
    }
}

fn answered(id: &str, answer: Answer) -> Event {
    let id = id.to_owned();
    Event::Answered { id, answer }
}

pub fn allowed(id: &str) -> Event {
    let grants = Vec::new();
    answered(id, Answer::Allow { grants })
}

/// Answers the one question of a form with its first choice.
pub fn replied(id: &str) -> Event {
    let value = Value::Choice {
        places: vec![0],
        own: None,
    };
    answered(id, Answer::Reply(vec![Some(value)]))
}

pub fn refused(id: &str) -> Event {
    let (reason, goes_on) = (None, true);
    answered(id, Answer::Refuse { reason, goes_on })
}

pub fn withdrawn(id: &str) -> Event {
    Event::Withdrawn {
        id: id.to_owned(),
        why: Why::Over,
    }
}

pub const REFUSED: Option<Outcome> = Some(Outcome::Refused { reason: None });
pub const WITHDRAWN: Option<Outcome> = Some(Outcome::Withdrawn(Why::Over));
pub const NOT_ANSWERED: Option<Outcome> = Some(Outcome::NotAnswered);
pub const ALLOWED: Option<Outcome> = Some(Outcome::Allowed {
    grants: Vec::new(),
    only_subagent: false,
});

/// The line of a request of the agent itself.
pub fn line(number: u64, outcome: Option<Outcome>) -> RequestLine {
    RequestLine {
        number,
        topic: Topic::Terminal,
        summary: String::new(),
        count: 1,
        subagent: None,
        server: None,
        outcome,
    }
}

pub fn said(text: &str, mark: Option<Mark>) -> Content {
    said_with(text, Vec::new(), mark)
}

pub fn said_with(text: &str, attachments: Vec<Attachment>, mark: Option<Mark>) -> Content {
    Content::Message {
        id: MessageId(text.to_owned()),
        text: text.to_owned(),
        attachments,
        mark,
    }
}

pub fn answer(text: &str) -> Content {
    Content::Answer(text.to_owned())
}

/// A tool call, how it went, and the number of the event with its output.
pub fn tool(input: &str, status: ToolStatus, output: Option<u64>) -> Content {
    asking_tool(input, status, output, &[])
}

/// A tool call with these requests.
pub fn asking_tool(
    input: &str,
    status: ToolStatus,
    output: Option<u64>,
    requests: &[RequestLine],
) -> Content {
    Content::Tool {
        tool: "shell".to_owned(),
        summary: input.to_owned(),
        status,
        output,
        requests: requests.to_vec(),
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
                let mut changes = news.tools.iter().rev();
                if let Some((_, now, event)) = changes.find(|(number, ..)| *number == row.number) {
                    (*status, *output) = (*now, *event);
                }
            }
            _ => {}
        }
    }
    assert_eq!(rest, None, "there is no answer that this can go on with");
    for (number, line) in news.requests {
        show_line(rows, number, line);
    }
    rows.extend(news.rows);
}

/// Puts the line into its row, in place of an earlier one about the same request.
fn show_line(rows: &mut [Row], number: u64, line: RequestLine) {
    let row = rows.iter_mut().find(|row| row.number == number);
    match row.map(|row| &mut row.content) {
        Some(Content::Request(shown)) => *shown = line,
        Some(Content::Tool { requests, .. }) => {
            match requests
                .iter_mut()
                .find(|shown| shown.number == line.number)
            {
                Some(shown) => *shown = line,
                None => requests.push(line),
            }
        }
        other => panic!("{other:?} has no line for {line:?}"),
    }
}
