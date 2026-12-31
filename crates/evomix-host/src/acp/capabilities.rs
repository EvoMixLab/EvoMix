use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::schema::{
    AgentCapabilities, Implementation, InitializeResponse, McpCapabilities, PromptCapabilities,
    SessionCapabilities, SessionCloseCapabilities, SessionResumeCapabilities,
};

pub(crate) const AGENT_NAME: &str = "evomix-claude-code";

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
        );
    InitializeResponse::new(ProtocolVersion::V1)
        .agent_capabilities(agent_capabilities)
        .auth_methods(Vec::new())
        .agent_info(Implementation::new(AGENT_NAME, env!("CARGO_PKG_VERSION")))
}
