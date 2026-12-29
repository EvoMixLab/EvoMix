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

/// The body of a `PermissionRequest` hook call.
#[derive(Debug, Clone, Deserialize)]
pub struct Request {
    pub tool_name: String,
    pub tool_input: Value,
    /// The rules that Claude Code would add if the person allowed this tool for good. Its form
    /// depends on the version, so it is read as it comes.
    #[serde(default)]
    pub permission_suggestions: Vec<Value>,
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
    Selected { option: String, reason: Option<String> },
    /// The dialog was closed without a choice. `stop_turn` is set when the whole turn is cancelled.
    Cancelled { stop_turn: bool },
    /// Nobody answered in time.
    Expired,
}

impl Request {
    /// The answers to offer for this request. Allowing for the session is only offered when Claude
    /// Code proposed a rule that could be added to it, and allowing in the project only when the
    /// person allows rules that are saved there.
    pub fn answers(&self, project_rules: bool) -> Vec<Answer> {
        let mut answers = vec![Answer::AllowOnce];
        if !self.allow_rules().is_empty() {
            answers.push(Answer::AllowSession);
            if project_rules {
                answers.push(Answer::AllowProject);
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

/// The body that answers the waiting hook call.
pub fn reply_body(request: &Request, reply: &Reply) -> Value {
    let decision = match reply {
        Reply::Selected { option, reason } => chosen(request, option, reason.as_deref()),
        Reply::Cancelled { stop_turn } => deny(CANCELLED, *stop_turn),
        Reply::Expired => deny(EXPIRED, false),
    };
    json!({
        "hookSpecificOutput": {
            "hookEventName": "PermissionRequest",
            "decision": decision,
        }
    })
}

fn chosen(request: &Request, option: &str, reason: Option<&str>) -> Value {
    let Some(answer) = Answer::from_id(option) else {
        return deny(INVALID, false);
    };
    match answer {
        Answer::AllowOnce => allow(request, Vec::new()),
        // A rule for the session must never be saved to the project's settings file.
        Answer::AllowSession => allow(request, request.rules_at("session")),
        Answer::AllowProject => allow(request, request.rules_at("localSettings")),
        Answer::RejectOnce => deny(DECLINED, false),
        Answer::RejectWithReason => deny(refusal(reason), false),
        Answer::RejectAndStop => deny(refusal(reason), true),
    }
}

/// What Claude is told when the person refuses without a reason.
fn refusal(reason: Option<&str>) -> &str {
    match reason {
        Some(text) if !text.trim().is_empty() => text,
        _ => DECLINED,
    }
}

/// An approval with the input that Claude Code proposed, and the rules that it adds, if any.
fn allow(request: &Request, permissions: Vec<Value>) -> Value {
    let mut decision = json!({"behavior": "allow", "updatedInput": request.tool_input});
    if !permissions.is_empty() {
        decision["updatedPermissions"] = Value::Array(permissions);
    }
    decision
}

fn deny(message: &str, interrupt: bool) -> Value {
    json!({"behavior": "deny", "message": message, "interrupt": interrupt})
}
