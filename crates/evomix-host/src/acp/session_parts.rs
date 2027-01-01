use agent_client_protocol::Error as AcpError;
use agent_client_protocol::v1::schema::{McpServer, McpServerStdio, Meta, SessionId};
use serde_json::Value;
use std::path::PathBuf;

use crate::acp::error::invalid_params;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SessionKind {
    New,
    Load,
    Resume,
}

pub(crate) struct SessionParts {
    pub kind: SessionKind,
    pub requested_id: Option<SessionId>,
    pub cwd: PathBuf,
    pub mcp_servers: Vec<McpServer>,
    pub additional_directories: Vec<PathBuf>,
    pub has_system_prompt: bool,
    pub has_config_options: bool,
    pub meta: Option<Meta>,
}

impl From<agent_client_protocol::v1::schema::NewSessionRequest> for SessionParts {
    fn from(request: agent_client_protocol::v1::schema::NewSessionRequest) -> Self {
        Self {
            kind: SessionKind::New,
            requested_id: None,
            cwd: request.cwd,
            mcp_servers: request.mcp_servers,
            additional_directories: request.additional_directories,
            has_system_prompt: request.system_prompt.is_some(),
            has_config_options: !request.config_options.is_empty(),
            meta: request.meta,
        }
    }
}

impl From<agent_client_protocol::v1::schema::LoadSessionRequest> for SessionParts {
    fn from(request: agent_client_protocol::v1::schema::LoadSessionRequest) -> Self {
        Self {
            kind: SessionKind::Load,
            requested_id: Some(request.session_id),
            cwd: request.cwd,
            mcp_servers: request.mcp_servers,
            additional_directories: request.additional_directories,
            has_system_prompt: request.system_prompt.is_some(),
            has_config_options: !request.config_options.is_empty(),
            meta: request.meta,
        }
    }
}

impl From<agent_client_protocol::v1::schema::ResumeSessionRequest> for SessionParts {
    fn from(request: agent_client_protocol::v1::schema::ResumeSessionRequest) -> Self {
        Self {
            kind: SessionKind::Resume,
            requested_id: Some(request.session_id),
            cwd: request.cwd,
            mcp_servers: request.mcp_servers,
            additional_directories: request.additional_directories,
            has_system_prompt: request.system_prompt.is_some(),
            has_config_options: !request.config_options.is_empty(),
            meta: request.meta,
        }
    }
}

pub(crate) fn meta_optional_string(
    meta: &Option<Meta>,
    key: &str,
) -> Result<Option<String>, AcpError> {
    let Some(value) = meta.as_ref().and_then(|meta_map| meta_map.get(key)) else {
        return Ok(None);
    };
    match value {
        Value::Null => Ok(None),
        Value::String(text) if !text.trim().is_empty() => Ok(Some(text.clone())),
        _ => Err(invalid_params(&format!("{key} must be a non-empty string"))),
    }
}

fn stdio_servers(servers: Vec<McpServer>) -> Result<Vec<McpServerStdio>, AcpError> {
    let mut out = Vec::with_capacity(servers.len());
    for (index, server) in servers.into_iter().enumerate() {
        match server {
            McpServer::Stdio(stdio) => out.push(stdio),
            McpServer::Http(_) => return Err(unsupported_mcp_type(index, "http")),
            McpServer::Sse(_) => return Err(unsupported_mcp_type(index, "sse")),
            _ => {
                return Err(invalid_params(&format!(
                    "mcpServers[{index}] is not a stdio server; only mcpServers with type \"stdio\" are supported"
                )));
            }
        }
    }
    Ok(out)
}

fn unsupported_mcp_type(index: usize, kind: &str) -> AcpError {
    invalid_params(&format!(
        "mcpServers[{index}].type is \"{kind}\"; only mcpServers with type \"stdio\" are supported"
    ))
}

/// Without a chosen mode no flag is passed, so Claude Code starts in the person's own mode; `default` means `manual`.
fn permission_mode(meta: &Option<Meta>) -> Result<Option<String>, AcpError> {
    match meta_optional_string(meta, "evomix/permissionMode")?.as_deref() {
        None => Ok(None),
        Some("manual" | "default") => Ok(Some("manual".to_owned())),
        Some(_) => Err(invalid_params(
            "evomix/permissionMode must be manual; other modes are not supported",
        )),
    }
}

/// Settings read from the request's `_meta` and `mcpServers` before the driver starts.
pub(crate) struct ParsedParts {
    pub mcp_servers: Vec<McpServerStdio>,
    pub model: Option<String>,
    pub permission_mode: Option<String>,
}

pub(crate) fn parse_parts(parts: &SessionParts) -> Result<ParsedParts, AcpError> {
    if !parts.additional_directories.is_empty() {
        return Err(invalid_params("additionalDirectories is not advertised"));
    }
    if parts.has_system_prompt {
        return Err(invalid_params("systemPrompt is not advertised"));
    }
    if parts.has_config_options {
        return Err(invalid_params("configOptions is not advertised"));
    }
    if !parts.cwd.is_absolute() {
        return Err(invalid_params("cwd must be an absolute path"));
    }
    let mcp_servers = stdio_servers(parts.mcp_servers.clone())?;
    let model = meta_optional_string(&parts.meta, "evomix/model")?;
    let permission_mode = permission_mode(&parts.meta)?;
    Ok(ParsedParts {
        mcp_servers,
        model,
        permission_mode,
    })
}
