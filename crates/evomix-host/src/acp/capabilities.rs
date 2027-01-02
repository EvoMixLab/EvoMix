use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::schema::{
    AgentCapabilities, Implementation, InitializeResponse, McpCapabilities, Meta,
    PromptCapabilities, SessionCapabilities, SessionCloseCapabilities, SessionResumeCapabilities,
};
use serde_json::Value;

pub(crate) const AGENT_NAME: &str = "evomix-claude-code";
const PROBLEM_KEY: &str = "evomix/problem";
const MESSAGE_TAKEN_KEY: &str = "evomix/messageTaken";
const OWN_WORK_KEY: &str = "evomix/ownWork";

/// The notifications of EvoMix's own that a client asked for in `clientCapabilities._meta`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ClientNotices {
    pub problem: bool,
    pub message_taken: bool,
    pub own_work: bool,
}

impl ClientNotices {
    /// Only the boolean `true` asks for a notice; any other value counts as not asked.
    pub fn from_initialize(params: &Value) -> Self {
        Self {
            problem: asks(params, PROBLEM_KEY),
            message_taken: asks(params, MESSAGE_TAKEN_KEY),
            own_work: asks(params, OWN_WORK_KEY),
        }
    }
}

/// What the client can show besides a permission request, as it says in `initialize`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClientForms {
    /// A form with fields.
    pub fields: bool,
    /// A page that the client opens in a browser.
    pub pages: bool,
}

impl ClientForms {
    pub(crate) fn from_initialize(params: &Value) -> Self {
        let shows = |mode| params["clientCapabilities"]["elicitation"][mode].is_object();
        Self {
            fields: shows("form"),
            pages: shows("url"),
        }
    }
}

fn asks(params: &Value, key: &str) -> bool {
    let pointer = format!("/clientCapabilities/_meta/{}", key.replace('/', "~1"));
    params.pointer(&pointer) == Some(&Value::Bool(true))
}

/// The notices EvoMix can send, in `agentCapabilities._meta`; each one still goes only to a client that asked.
fn advertised_meta() -> Meta {
    let mut meta = Meta::new();
    meta.insert(PROBLEM_KEY.to_owned(), Value::Bool(true));
    meta.insert(MESSAGE_TAKEN_KEY.to_owned(), Value::Bool(true));
    meta.insert(OWN_WORK_KEY.to_owned(), Value::Bool(true));
    meta
}

/// Returns the `initialize` response advertising only the implemented ACP v1 surface.
pub fn initialize_response() -> InitializeResponse {
    let agent_capabilities = AgentCapabilities::new()
        .load_session(true)
        .prompt_capabilities(
            PromptCapabilities::new()
                .image(false)
                .audio(false)
                .embedded_context(false),
        )
        .mcp_capabilities(McpCapabilities::new().http(false).sse(false))
        .session_capabilities(
            SessionCapabilities::new()
                .close(SessionCloseCapabilities::new())
                .resume(SessionResumeCapabilities::new()),
        )
        .meta(advertised_meta());
    InitializeResponse::new(ProtocolVersion::V1)
        .agent_capabilities(agent_capabilities)
        .auth_methods(Vec::new())
        .agent_info(Implementation::new(AGENT_NAME, env!("CARGO_PKG_VERSION")))
}
