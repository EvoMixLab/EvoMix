//! The `PermissionRequest` hook: what Claude Code asks, and the decision that answers it.

use serde::Deserialize;
use serde_json::{Value, json};

/// What Claude is told when the person refuses without a reason.
pub const DECLINED: &str = "The user declined this tool use.";

/// The message when the dialog was closed without a choice.
pub const CANCELLED: &str = "Cancelled by user";

/// The message when the answer names an option that was never offered.
pub const INVALID: &str = "Invalid permission option";

/// The message when nobody answered in time.
pub const EXPIRED: &str = "The permission request expired without an answer.";

/// The tool that asks the person a question instead of running something.
pub const ASK_USER_QUESTION: &str = "AskUserQuestion";

/// What Claude is told when it asks a question that this client cannot show yet.
pub const QUESTIONS_UNSUPPORTED: &str =
    "This client cannot show questions yet. Ask the person in plain text instead.";

/// The body of a `PermissionRequest` hook call.
#[derive(Debug, Clone, Deserialize)]
pub struct Request {
    pub tool_name: String,
    pub tool_input: Value,
    /// The rules that Claude Code would add if the person allowed this tool for good. Its form
    /// depends on the version, so it is read as it comes.
    #[serde(default, deserialize_with = "nullable_suggestions")]
    pub permission_suggestions: Vec<Value>,
}

/// Reads `permission_suggestions`, which Claude Code writes as `null` for some tools, as an empty
/// list.
fn nullable_suggestions<'de, D>(deserializer: D) -> Result<Vec<Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<Vec<Value>>::deserialize(deserializer)?.unwrap_or_default())
}

/// What a person can answer to a permission request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    AllowOnce,
    AllowSession,
    AllowProject,
    RejectOnce,
    RejectWithReason,
    RejectAndStop,
}

impl Answer {
    const ALL: [Self; 6] = [
        Self::AllowOnce,
        Self::AllowSession,
        Self::AllowProject,
        Self::RejectOnce,
        Self::RejectWithReason,
        Self::RejectAndStop,
    ];

    /// The identifier that the ACP option carries.
    pub fn id(self) -> &'static str {
        match self {
            Self::AllowOnce => "allow-once",
            Self::AllowSession => "allow-session",
            Self::AllowProject => "allow-always-project",
            Self::RejectOnce => "reject-once",
            Self::RejectWithReason => "reject-with-reason",
            Self::RejectAndStop => "reject-and-stop",
        }
    }

    /// The answer that an option identifier stands for, if it stands for one.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|answer| answer.id() == id)
    }
}

/// What the client decided about a waiting permission request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// The person chose an option, by the identifier that it came with. A rejection can carry the
    /// reason that the person wrote.
    Selected {
        option: String,
        reason: Option<String>,
    },
    /// The dialog was closed without a choice. `stop_turn` is set when the whole turn is cancelled.
    Cancelled { stop_turn: bool },
    /// Nobody answered in time.
    Expired,
}

impl Request {
    /// The answers to offer for this request. Allowing for the session is only offered when Claude
    /// Code proposed a rule that could be added to it, and allowing in the project only when the
    /// person allows rules that are saved there. A question can only be refused for now: answering
    /// it sends the chosen answers back in `updatedInput`, which is a branch of its own.
    pub fn answers(&self, project_rules: bool) -> Vec<Answer> {
        let mut answers = Vec::new();
        if self.tool_name != ASK_USER_QUESTION {
            answers.push(Answer::AllowOnce);
            if !self.allow_rules().is_empty() {
                answers.push(Answer::AllowSession);
                if project_rules {
                    answers.push(Answer::AllowProject);
                }
            }
        }
        answers.extend([
            Answer::RejectOnce,
            Answer::RejectWithReason,
            Answer::RejectAndStop,
        ]);
        answers
    }

    /// The suggestions of Claude Code that would allow this tool.
    fn allow_rules(&self) -> Vec<&Value> {
        self.permission_suggestions
            .iter()
            .filter(|suggestion| {
                suggestion["type"] == "addRules"
                    && suggestion["behavior"] == "allow"
                    && suggestion["rules"]
                        .as_array()
                        .is_some_and(|rules| !rules.is_empty())
            })
            .collect()
    }

    /// The rules that would allow this tool, kept at `destination` instead of where Claude Code
    /// proposed to save them.
    fn rules_at(&self, destination: &str) -> Vec<Value> {
        self.allow_rules()
            .into_iter()
            .map(|suggestion| {
                let mut rule = suggestion.clone();
                rule["destination"] = json!(destination);
                rule
            })
            .collect()
    }
}

/// The refusal that this reply sends to Claude Code, unless it lets the tool run. Claude Code does
/// not report a refused tool call as failed, so the client closes the tool call with this message
/// itself.
pub fn refusal(request: &Request, reply: &Reply, project_rules: bool) -> Option<Refusal> {
    match outcome(request, reply, project_rules) {
        Outcome::Allow(_) => None,
        Outcome::Deny(refusal) => Some(refusal),
    }
}

/// The body that answers the waiting hook call.
pub fn reply_body(request: &Request, reply: &Reply, project_rules: bool) -> Value {
    let decision = match outcome(request, reply, project_rules) {
        Outcome::Allow(Approval::Once) => approve(request, Vec::new()),
        // A rule for the session must never be saved to the project's settings file.
        Outcome::Allow(Approval::Session) => approve(request, request.rules_at("session")),
        Outcome::Allow(Approval::Project) => approve(request, request.rules_at("localSettings")),
        Outcome::Deny(refusal) => deny(&refusal.message, refusal.interrupt),
    };
    json!({
        "hookSpecificOutput": {
            "hookEventName": "PermissionRequest",
            "decision": decision,
        }
    })
}

enum Outcome {
    Allow(Approval),
    Deny(Refusal),
}

#[derive(Clone, Copy)]
enum Approval {
    Once,
    Session,
    Project,
}

/// What Claude is told when a permission request is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// The message that Claude receives and that the tool call shows.
    pub message: String,
    /// Whether the refusal also stops the turn.
    pub interrupt: bool,
}

fn outcome(request: &Request, reply: &Reply, project_rules: bool) -> Outcome {
    match reply {
        Reply::Selected { option, reason } => {
            if request.tool_name == ASK_USER_QUESTION {
                return question_outcome(option, reason.as_deref());
            }
            let Some(answer) = Answer::from_id(option) else {
                return refused(INVALID, false);
            };
            // An option that was not offered is never taken, such as a project rule when the
            // person does not allow rules to be saved there.
            if !request.answers(project_rules).contains(&answer) {
                return refused(INVALID, false);
            }
            match answer {
                Answer::AllowOnce => Outcome::Allow(Approval::Once),
                Answer::AllowSession => Outcome::Allow(Approval::Session),
                Answer::AllowProject => Outcome::Allow(Approval::Project),
                Answer::RejectOnce => refused(DECLINED, false),
                Answer::RejectWithReason => refused(denial_message(reason.as_deref()), false),
                Answer::RejectAndStop => refused(denial_message(reason.as_deref()), true),
            }
        }
        Reply::Cancelled { stop_turn } => refused(CANCELLED, *stop_turn),
        Reply::Expired => refused(EXPIRED, false),
    }
}

/// A question can only be refused: an allow option would approve the call without an answer.
fn question_outcome(option: &str, reason: Option<&str>) -> Outcome {
    match Answer::from_id(option) {
        Some(Answer::RejectOnce) => refused(DECLINED, false),
        Some(Answer::RejectWithReason) => refused(denial_message(reason), false),
        Some(Answer::RejectAndStop) => refused(denial_message(reason), true),
        _ => refused(QUESTIONS_UNSUPPORTED, false),
    }
}

fn refused(message: &str, interrupt: bool) -> Outcome {
    Outcome::Deny(Refusal {
        message: message.to_owned(),
        interrupt,
    })
}

/// What Claude is told when the person refuses without a reason.
fn denial_message(reason: Option<&str>) -> &str {
    match reason {
        Some(text) if !text.trim().is_empty() => text,
        _ => DECLINED,
    }
}

/// An approval with the input that Claude Code proposed, and the rules that it adds, if any.
fn approve(request: &Request, permissions: Vec<Value>) -> Value {
    let mut decision = json!({"behavior": "allow", "updatedInput": request.tool_input});
    if !permissions.is_empty() {
        decision["updatedPermissions"] = Value::Array(permissions);
    }
    decision
}

fn deny(message: &str, interrupt: bool) -> Value {
    json!({"behavior": "deny", "message": message, "interrupt": interrupt})
}
