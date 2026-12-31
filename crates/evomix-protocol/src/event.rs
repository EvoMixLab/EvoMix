use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{Answer, Attachment, MessageId, Request, Why};

/// Something that happened in a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Event {
    /// A message from a person.
    Message {
        id: MessageId,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<Attachment>,
    },
    /// The agent can work. The identifier resumes this session later.
    Ready { session: String },
    /// A piece of the agent's answer.
    Text(String),
    /// The agent started to use a tool, such as a command.
    ToolStarted {
        id: String,
        tool: String,
        input: String,
    },
    /// What the tool of the same identifier returned.
    ToolFinished {
        id: String,
        output: String,
        failed: bool,
    },
    /// The agent changed this file.
    FileChanged { path: PathBuf },
    /// The tokens that the agent used since the previous such event.
    Usage {
        input_tokens: u64,
        output_tokens: u64,
    },
    /// The agent reported an error, and the session goes on.
    Failed(String),
    /// The agent has finished and waits for the next message.
    Waiting,
    /// The agent asks a person, and waits for the answer.
    Asked { id: String, request: Box<Request> },
    /// A person has answered the open request with this identifier.
    Answered { id: String, answer: Answer },
    /// The agent does not wait any more for the answer to the open request with this identifier.
    Withdrawn { id: String, why: Why },
    /// The agent has taken the messages up to this number into its own conversation.
    Taken { through: u64 },
    /// A hook in the person's settings, or a rule of the agent itself, keeps the text from the agent:
    /// every message from the first of these numbers to the other. The agent never gets them, and
    /// the session goes on.
    Blocked {
        first: u64,
        through: u64,
        reason: String,
    },
    /// Somebody stopped the agent, and nothing that it started could be found afterwards. This is the
    /// last event of its run.
    Stopped,
    /// The agent ended by itself, or it could not be stopped cleanly. This is the last event of its
    /// run.
    Ended { status: String, errors: String },
    /// EvoMix ended while the agent was running. This is the last event of its run.
    Interrupted,
}

/// An event with the number that it has in its session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionEvent {
    pub number: u64,
    pub event: Event,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AttachmentKind;

    /// Sessions in databases have these forms, so a change here makes them unreadable.
    #[test]
    fn an_event_keeps_its_stored_form() -> Result<(), serde_json::Error> {
        for (event, form) in forms_of_talking().into_iter().chain(forms_of_work()) {
            assert_eq!(serde_json::to_string(&event)?, form);
            assert_eq!(serde_json::from_str::<Event>(form)?, event);
        }
        Ok(())
    }

    fn forms_of_talking() -> Vec<(Event, &'static str)> {
        let owned = str::to_owned;
        let message = Event::Message {
            id: MessageId(owned("m1")),
            text: owned("hello"),
            attachments: Vec::new(),
        };
        let attached = Event::Message {
            id: MessageId(owned("m2")),
            text: String::new(),
            attachments: vec![Attachment {
                id: owned("7c9f"),
                kind: AttachmentKind::Folder,
                name: owned("design"),
                path: Some(owned("/work/design")),
                size: None,
                modified: None,
                copy: None,
            }],
        };
        let ready = Event::Ready {
            session: owned("s1"),
        };
        let blocked = Event::Blocked {
            first: 3,
            through: 4,
            reason: owned("it has a password"),
        };
        let ended = Event::Ended {
            status: owned("exit status: 3"),
            errors: owned("out of memory"),
        };
        vec![
            (
                message,
                r#"{"type":"message","data":{"id":"m1","text":"hello"}}"#,
            ),
            (
                attached,
                r#"{"type":"message","data":{"id":"m2","text":"","attachments":[{"id":"7c9f","kind":"folder","name":"design","path":"/work/design"}]}}"#,
            ),
            (ready, r#"{"type":"ready","data":{"session":"s1"}}"#),
            (Event::Text(owned("a")), r#"{"type":"text","data":"a"}"#),
            (Event::Waiting, r#"{"type":"waiting"}"#),
            (
                Event::Taken { through: 3 },
                r#"{"type":"taken","data":{"through":3}}"#,
            ),
            (
                blocked,
                r#"{"type":"blocked","data":{"first":3,"through":4,"reason":"it has a password"}}"#,
            ),
            (Event::Stopped, r#"{"type":"stopped"}"#),
            (
                ended,
                r#"{"type":"ended","data":{"status":"exit status: 3","errors":"out of memory"}}"#,
            ),
            (Event::Interrupted, r#"{"type":"interrupted"}"#),
        ]
    }

    fn forms_of_work() -> Vec<(Event, &'static str)> {
        let owned = str::to_owned;
        let started = Event::ToolStarted {
            id: owned("t1"),
            tool: owned("shell"),
            input: owned("ls"),
        };
        let finished = Event::ToolFinished {
            id: owned("t1"),
            output: owned("notes"),
            failed: false,
        };
        let changed = Event::FileChanged {
            path: PathBuf::from("/work/notes"),
        };
        let usage = Event::Usage {
            input_tokens: 12,
            output_tokens: 3,
        };
        vec![
            (
                started,
                r#"{"type":"tool_started","data":{"id":"t1","tool":"shell","input":"ls"}}"#,
            ),
            (
                finished,
                r#"{"type":"tool_finished","data":{"id":"t1","output":"notes","failed":false}}"#,
            ),
            (
                changed,
                r#"{"type":"file_changed","data":{"path":"/work/notes"}}"#,
            ),
            (
                usage,
                r#"{"type":"usage","data":{"input_tokens":12,"output_tokens":3}}"#,
            ),
            (Event::Failed(owned("b")), r#"{"type":"failed","data":"b"}"#),
        ]
    }
}
