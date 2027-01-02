//! The handshake that opens a session: `initialize`, then `session/new`, or `session/resume` with
//! the identifier from before.

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::schema::{
    ClientCapabilities, Implementation, InitializeRequest, InitializeResponse, NewSessionRequest,
    NewSessionResponse, ResumeSessionRequest,
};
use serde_json::{Map, Value, json};

use super::failures::{self, Failure};
use super::{ClaudeCode, message};
use crate::{Event, Setup, Step};

pub const INITIALIZE: u64 = 1;
pub const OPEN: u64 = 2;

/// How far the handshake has got.
#[derive(Default)]
pub enum Stage {
    /// `start` has not been called yet.
    #[default]
    Fresh,
    Initializing,
    Opening,
    Open(String),
}

impl ClaudeCode {
    pub(super) fn begin(&mut self, setup: &Setup) -> Step {
        self.folder.clone_from(&setup.folder);
        self.resume.clone_from(&setup.resume);
        self.model.clone_from(&setup.model);
        self.last_id = OPEN;
        let request = InitializeRequest::new(ProtocolVersion::V1)
            .client_capabilities(ClientCapabilities::new().meta(extensions()))
            .client_info(
                Implementation::new("evomix", env!("CARGO_PKG_VERSION"))
                    .title(String::from("EvoMix")),
            );
        match message::encode(&request) {
            Ok(params) => {
                self.stage = Stage::Initializing;
                let line = message::request(INITIALIZE, "initialize", &params);
                Step {
                    lines: vec![line],
                    ..Step::default()
                }
            }
            Err(reason) => self.start_again(failures::lost_session(self.resume.is_some(), &reason)),
        }
    }

    /// The answer to `initialize`. Only version 1 goes on to the session.
    pub(super) fn initialized(&mut self, outcome: Result<Value, Value>) -> Step {
        let resuming = self.resume.is_some();
        let result = match outcome {
            Ok(result) => result,
            Err(error) => {
                return self.start_again(failures::start(resuming, &Failure::read(&error)));
            }
        };
        let version = result["protocolVersion"].to_string();
        match serde_json::from_value::<InitializeResponse>(result) {
            Ok(response) if response.protocol_version == ProtocolVersion::V1 => self.open_session(),
            Ok(_) => self.start_again(failures::wrong_version(resuming, &version)),
            Err(error) => {
                let reason = error.to_string();
                self.start_again(failures::unreadable_answer(resuming, &reason))
            }
        }
    }

    fn open_session(&mut self) -> Step {
        let model = self.model.as_deref();
        let model = model.map(|model| ("evomix/model".to_owned(), json!(model)));
        let mut meta = Map::from_iter(model);
        let folder = self.folder.clone();
        let (method, params) = match self.resume.clone() {
            Some(session) => {
                if self.is_manual {
                    meta.insert("evomix/permissionMode".to_owned(), json!("manual"));
                }
                let request = ResumeSessionRequest::new(session, folder).meta(filled(meta));
                ("session/resume", message::encode(&request))
            }
            None => {
                let request = NewSessionRequest::new(folder).meta(filled(meta));
                ("session/new", message::encode(&request))
            }
        };
        match params {
            Ok(params) => {
                self.stage = Stage::Opening;
                let line = message::request(OPEN, method, &params);
                Step {
                    lines: vec![line],
                    ..Step::default()
                }
            }
            Err(reason) => self.start_again(failures::lost_session(self.resume.is_some(), &reason)),
        }
    }

    /// The answer to `session/new` or `session/resume`. From then on the session is open.
    pub(super) fn opened(&mut self, outcome: Result<Value, Value>) -> Step {
        let resume = self.resume.clone();
        let result = match outcome {
            Ok(result) => result,
            Err(error) => {
                let failure = Failure::read(&error);
                return self.start_again(failures::start(resume.is_some(), &failure));
            }
        };
        let session = match resume {
            Some(session) => session,
            None => match serde_json::from_value::<NewSessionResponse>(result) {
                Ok(response) if !response.session_id.0.is_empty() => {
                    response.session_id.0.to_string()
                }
                _ => {
                    let said = "Claude Code did not say which session it has opened.";
                    return self.start_again(failures::lost_session(false, said));
                }
            },
        };
        self.stage = Stage::Open(session.clone());
        Step {
            events: vec![Event::Ready { session }],
            ..Step::default()
        }
    }
}

/// What EvoMix can take from Claude Code beyond ACP. Each one is a key in `_meta`.
fn extensions() -> Map<String, Value> {
    ["evomix/problem", "evomix/messageTaken", "evomix/ownWork"]
        .into_iter()
        .map(|key| (key.to_owned(), json!(true)))
        .collect()
}

fn filled(meta: Map<String, Value>) -> Option<Map<String, Value>> {
    (!meta.is_empty()).then_some(meta)
}
