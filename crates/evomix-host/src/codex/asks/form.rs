use evomix_protocol::Answer;
use serde_json::{Value, json};

pub const COMMAND: &str = "item/commandExecution/requestApproval";
pub const FILES: &str = "item/fileChange/requestApproval";
pub const RIGHTS: &str = "item/permissions/requestApproval";
pub const TOOL: &str = "mcpServer/elicitation/request";

/// The thread and the identifier by which Codex finds the request when the answer comes. Of two with the
/// same name it only knows the last one, and that one need not arrive last.
pub type Name = (String, String);

/// How Codex wants to have the answer.
pub enum Form {
    Decision,
    /// It gets the same rights that it has asked for.
    Rights(Value),
    /// Codex asks for its tools with the form of a server that has no fields.
    Tool,
}

impl Form {
    /// `None` for what EvoMix cannot show yet.
    pub fn of(method: &str, params: &Value) -> Option<Self> {
        match method {
            COMMAND | FILES => Some(Self::Decision),
            RIGHTS => Some(Self::Rights(params["permissions"].clone())),
            TOOL if is_tool(params) => Some(Self::Tool),
            _ => None,
        }
    }

    /// Only for a decision. With rights, the answer itself says which ones, and `Calls` knows the names of
    /// the tools.
    pub fn name(&self, params: &Value) -> Option<Name> {
        let Self::Decision = self else {
            return None;
        };
        let id = params["approvalId"]
            .as_str()
            .or(params["itemId"].as_str())?;
        Some((params["threadId"].as_str()?.to_owned(), id.to_owned()))
    }

    pub fn result(&self, answer: &Answer) -> Value {
        let lasts = matches!(answer, Answer::Allow { grants } if !grants.is_empty());
        match (answer, self) {
            (Answer::Allow { .. }, Self::Decision) => {
                json!({ "decision": if lasts { "acceptForSession" } else { "accept" } })
            }
            (Answer::Allow { .. }, Self::Rights(wanted)) => {
                json!({ "permissions": wanted, "scope": if lasts { "session" } else { "turn" } })
            }
            (Answer::Allow { .. }, Self::Tool) => {
                let meta = lasts.then(|| json!({ "persist": "session" }));
                json!({ "action": "accept", "content": null, "_meta": meta })
            }
            (Answer::Refuse { goes_on: false, .. }, Self::Decision) => {
                json!({ "decision": "cancel" })
            }
            (Answer::Refuse { .. } | Answer::Reply(_), _) => self.refusal(),
        }
    }

    /// Codex goes on without it.
    pub fn refusal(&self) -> Value {
        match self {
            Self::Decision => json!({ "decision": "decline" }),
            Self::Rights(_) => json!({ "permissions": {}, "scope": "turn" }),
            Self::Tool => json!({ "action": "decline", "content": null, "_meta": null }),
        }
    }
}

/// A server can say the same about a form with fields or about a page, and nobody would see those. So
/// everything has to be as Codex itself writes it.
fn is_tool(params: &Value) -> bool {
    params["_meta"]["codex_approval_kind"] == "mcp_tool_call"
        && params["mode"] == "form"
        && params["requestedSchema"] == json!({ "type": "object", "properties": {} })
}
