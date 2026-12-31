//! The MCP servers a session's request names: its stdio servers go into a `--mcp-config` file.

use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::PathBuf;

use agent_client_protocol::v1::schema::McpServerStdio;
use serde_json::{Map, Value, json};

use crate::acp::driver::{DriverError, SessionSpec};

/// Writes the session's stdio MCP servers into a `0600` file next to its settings file and
/// returns its path; `None` when the session names no servers.
pub(crate) async fn write_config(spec: &SessionSpec) -> Result<Option<PathBuf>, DriverError> {
    if spec.mcp_servers.is_empty() {
        return Ok(None);
    }
    let dir = spec.settings_path.parent().ok_or_else(|| {
        DriverError::general("the session's settings file has no folder for the MCP config")
    })?;
    let path = dir.join("mcp.json");
    let bytes = serde_json::to_vec_pretty(&config_json(&spec.mcp_servers)?).map_err(|error| {
        DriverError::general(format!("the MCP config could not be encoded: {error}"))
    })?;
    // The file is written off the async workers, as the settings file is.
    let target = path.clone();
    let written = tokio::task::spawn_blocking(move || write_private(&target, &bytes))
        .await
        .map_err(|error| {
            DriverError::general(format!("the MCP config was not written: {error}"))
        })?;
    written.map_err(|error| {
        DriverError::general(format!(
            "the MCP config at {} could not be written: {error}",
            path.display()
        ))
    })?;
    Ok(Some(path))
}

/// The `--mcp-config` JSON of the stdio servers, keyed by their names.
fn config_json(servers: &[McpServerStdio]) -> Result<Value, DriverError> {
    let mut entries = Map::new();
    for server in servers {
        let command = server.command.to_str().ok_or_else(|| {
            DriverError::invalid_params(format!(
                "The MCP server `{}` has a command path that is not UTF-8",
                server.name
            ))
        })?;
        let mut env = Map::new();
        for variable in &server.env {
            let value = Value::String(variable.value.clone());
            if env.insert(variable.name.clone(), value).is_some() {
                return Err(DriverError::invalid_params(format!(
                    "The MCP server `{}` names the variable `{}` twice",
                    server.name, variable.name
                )));
            }
        }
        let entry = json!({"command": command, "args": server.args, "env": env});
        if entries.insert(server.name.clone(), entry).is_some() {
            return Err(DriverError::invalid_params(format!(
                "The MCP servers name `{}` twice",
                server.name
            )));
        }
    }
    Ok(json!({"mcpServers": entries}))
}

fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(bytes)?;
    drop(file);
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}
