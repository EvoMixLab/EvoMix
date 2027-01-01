//! The words that people read when Claude Code fails. The first line says what is wrong, the next
//! one says what to do, and the last one is what Claude Code said.

use serde_json::Value;

const CANNOT_START: &str = "Claude Code cannot start a session.";
const CANNOT_GO_ON: &str = "Claude Code cannot go on with this session.";
const FIX_AND_SEND: &str = "Fix the cause, and then send the message again.";
const CHANGE_SETTINGS: &str = "Change its settings, and then send the message again.";
const SEND_OR_NEW: &str = "Send the message again, or start a new session.";
const UPDATE_AND_SEND: &str = "Update EvoMix or Claude Code, and then send the message again.";
const SEND_AGAIN: &str = "Send the message again.";
const IF_IT_HAPPENS_AGAIN: &str = "If it happens again, update EvoMix.";
const ENDED: &str = "Claude Code has ended.";
const SEND_TO_START: &str = "Send a message to start it again.";
const MISSED_EVENT: &str = "EvoMix has missed an event of Claude Code.";
const MISSED_EVENT_ADVICE: &str =
    "Send a message to start Claude Code again. The conversation is complete.";
const START_AGAIN: &str = "Send a message to start Claude Code again.";
const CANNOT_READ_CONVERSATION: &str = "Claude Code cannot read its conversation.";
const UNNAMED_MCP: &str = "An MCP server of Claude Code does not work.";
const CHECK_SETTINGS: &str = "Check it in the settings of Claude Code.";
const SIGN_IN: &str = "Claude Code could not sign in.";
const SIGN_IN_ADVICE: &str =
    "Run \"claude\" in a terminal and sign in. Then send the message again.";
const NO_REASON: &str = "Claude Code gave no reason.";
const NO_ANSWER: &str = "Claude Code could not answer the message.";
const NO_EVENTS: &str = "EvoMix gets no events from Claude Code.";
const NO_EVENTS_ADVICE: &str = "Add \"http://127.0.0.1:*\" to \"allowedHttpHookUrls\" in the settings of Claude Code. \
    Do not send the message again, because Claude Code has it.";
const UNCONFIRMED: &str = "EvoMix cannot tell whether Claude Code has the message.";
const UNCONFIRMED_ADVICE: &str = "Ask Claude Code about it before you send it again.";
const CHECK_SPACE: &str =
    "Check that the disk has free space and that Claude Code may write to the folder.";
const CHANGE_AND_SEND: &str = "Change the message, and then send it again.";
const ONE_TEXT: &str =
    "Claude Code would get them as one text. Send them one by one, or change the first one.";

pub const NOT_OPEN: &str = "Claude Code has not opened a session yet.\nSend the message again.";
pub const NOT_TAKEN: &str = "Claude Code did not take the message.\nSend the message again.";
pub const TAKEN_UNSENT: &str =
    "Claude Code took a message that EvoMix did not send.\nIf it happens again, update EvoMix.";

pub const UNKNOWN_ANSWER: &str = "Claude Code answered a request that EvoMix does not wait for.\nIf it happens again, update EvoMix.";

pub struct Failure {
    pub code: Option<i64>,
    pub kind: Option<String>,
    pub message: String,
    pub detail: String,
}

impl Failure {
    pub fn read(error: &Value) -> Self {
        let data = &error["data"];
        Self {
            code: error["code"].as_i64(),
            kind: data["kind"]
                .as_str()
                .filter(|kind| !kind.is_empty())
                .map(str::to_owned),
            message: error["message"].as_str().unwrap_or_default().to_owned(),
            detail: data["detail"].as_str().unwrap_or_default().to_owned(),
        }
    }

    /// What Claude Code said: its detail, else its message, else that it gave no reason.
    fn said(&self) -> &str {
        if !self.detail.is_empty() {
            &self.detail
        } else if !self.message.is_empty() {
            &self.message
        } else {
            NO_REASON
        }
    }

    /// For a kind that has no words here: the message can say what to do, and the detail only what
    /// has happened.
    fn everything(&self) -> String {
        let is_repeated = self.message.contains(&self.detail);
        let detail = if is_repeated { "" } else { &self.detail };
        let said = join(&[&self.message, detail]);
        if said.is_empty() {
            return NO_REASON.to_owned();
        }
        said
    }
}

pub fn start(resuming: bool, failure: &Failure) -> String {
    match failure.kind.as_deref() {
        Some("authentication_failed") => sign_in(&failure.detail),
        Some("hooks_unreachable") => join(&[no_session(resuming), CHANGE_SETTINGS, failure.said()]),
        _ => lost_session(resuming, &failure.everything()),
    }
}

pub fn lost_session(resuming: bool, said: &str) -> String {
    let advice = if resuming { SEND_OR_NEW } else { FIX_AND_SEND };
    join(&[no_session(resuming), advice, said])
}

fn no_session(resuming: bool) -> &'static str {
    if resuming { CANNOT_GO_ON } else { CANNOT_START }
}

pub fn wrong_version(resuming: bool, version: &str) -> String {
    let said = format!(
        "Claude Code answered with protocol version {version}, and EvoMix needs version 1."
    );
    join(&[no_session(resuming), UPDATE_AND_SEND, &said])
}

/// A text of Claude Code that has no identifier of its message, so the bridge cannot place it.
pub const NO_MESSAGE_ID: &str = "Claude Code sent a text without the identifier of its message.\nIf it happens again, update EvoMix.";

/// A request of Claude Code that has no shape that the bridge can read.
pub fn unreadable_request(reason: &str) -> String {
    join(&[
        "Claude Code asked for permission in a way that EvoMix cannot read.",
        IF_IT_HAPPENS_AGAIN,
        reason,
    ])
}

/// An update of Claude Code that has no shape that the bridge can read.
pub fn unreadable_update(reason: &str) -> String {
    join(&[
        "Claude Code sent an update that EvoMix cannot read.",
        IF_IT_HAPPENS_AGAIN,
        reason,
    ])
}

pub fn unreadable_answer(resuming: bool, reason: &str) -> String {
    let said = format!("EvoMix cannot read the answer of Claude Code: {reason}");
    lost_session(resuming, &said)
}

/// A line of Claude Code that is no message. Its first 200 characters are shown.
pub fn unreadable(line: &str) -> String {
    let start: String = line.chars().take(200).collect();
    join(&[
        "Claude Code sent a line that EvoMix cannot read.",
        IF_IT_HAPPENS_AGAIN,
        &start,
    ])
}

/// An answer to a prompt that cannot be read, so the end of its turn is not known.
pub fn unreadable_turn(reason: &str) -> String {
    join(&[
        "Claude Code ended a message in a way that EvoMix cannot read.",
        IF_IT_HAPPENS_AGAIN,
        reason,
    ])
}

/// What the person reads when Claude Code refuses a message, which then never reaches it. With
/// `several`, the message is a text of several messages.
pub fn refused(several: bool, failure: &Failure) -> String {
    let (headline, advice) = if several {
        (
            "EvoMix cannot send these messages to Claude Code.",
            ONE_TEXT,
        )
    } else {
        (
            "EvoMix cannot send this message to Claude Code.",
            CHANGE_AND_SEND,
        )
    };
    join(&[headline, advice, failure.said()])
}

/// A prompt that Claude Code answers with an error. The second value tells whether the session has
/// to start again, for the kinds that end it for good. Whether the message was taken is left out.
pub fn turn(failure: &Failure) -> (String, bool) {
    let said = failure.said();
    match failure.kind.as_deref() {
        Some("authentication_failed") => (sign_in(&failure.detail), true),
        Some("rate_limit") => {
            let advice = "Wait until the limit is reset, and then send the message again.";
            let headline = "Claude Code has reached its usage limit.";
            (join(&[headline, advice, said]), false)
        }
        Some("agent_ended") => (ended(&failure.detail), true),
        Some("hook_fault") => (missed_event(&failure.detail), true),
        Some("message_not_accepted") => {
            let headline = "Claude Code did not accept the message.";
            (join(&[headline, SEND_AGAIN, said]), true)
        }
        Some("message_unconfirmed") => (join(&[UNCONFIRMED, UNCONFIRMED_ADVICE, said]), true),
        Some("hooks_unreachable") => (join(&[NO_EVENTS, NO_EVENTS_ADVICE, said]), true),
        Some("not_saved") => {
            let headline = "Claude Code cannot save the conversation.";
            (join(&[headline, CHECK_SPACE, said]), false)
        }
        Some("transcript_unreadable") => (
            join(&[CANNOT_READ_CONVERSATION, START_AGAIN, &failure.detail]),
            true,
        ),
        None if failure.code == Some(-32002) => (lost_session(true, said), true),
        // For the errors of the model, the message only repeats the kind.
        Some(
            "account_on_hold"
            | "billing_error"
            | "cloud_credential_error"
            | "invalid_request"
            | "model_error"
            | "model_not_found"
            | "oauth_org_not_allowed"
            | "server_error"
            | "unknown",
        ) => (join(&[NO_ANSWER, SEND_AGAIN, said]), false),
        _ => (join(&[NO_ANSWER, SEND_AGAIN, &failure.everything()]), false),
    }
}

/// A problem that Claude Code reports outside a prompt. The second value tells whether the session
/// has to start again.
pub fn problem(kind: &str, server: Option<&str>, detail: &str) -> (String, bool) {
    match kind {
        "mcp_server_failed" => {
            let headline = match server {
                Some(name) if !name.is_empty() => format!("The MCP server {name} does not work."),
                _ => UNNAMED_MCP.to_owned(),
            };
            (join(&[headline.as_str(), CHECK_SETTINGS, detail]), false)
        }
        "agent_ended" => (ended(detail), true),
        "hook_fault" => (missed_event(detail), true),
        "transcript_unreadable" => (
            join(&[
                "Claude Code cannot read some lines of its conversation.",
                detail,
            ]),
            false,
        ),
        _ => (
            join(&[
                "Claude Code reported a problem.",
                IF_IT_HAPPENS_AGAIN,
                detail,
            ]),
            false,
        ),
    }
}

/// A notice of Claude Code that has no shape that the bridge can read.
pub fn unreadable_notice(reason: &str) -> String {
    join(&[
        "Claude Code sent a notice that EvoMix cannot read.",
        IF_IT_HAPPENS_AGAIN,
        reason,
    ])
}

/// Claude Code has ended. What Claude Code says about it is only the detail.
fn ended(detail: &str) -> String {
    join(&[ENDED, SEND_TO_START, detail])
}

/// EvoMix has lost an event of Claude Code, so it does not know the session any more. Only the
/// detail of Claude Code is shown, never the message of the server.
fn missed_event(detail: &str) -> String {
    join(&[MISSED_EVENT, MISSED_EVENT_ADVICE, detail])
}

fn sign_in(detail: &str) -> String {
    join(&[SIGN_IN, SIGN_IN_ADVICE, detail])
}

fn join(lines: &[&str]) -> String {
    lines
        .iter()
        .filter(|line| !line.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join("\n")
}
