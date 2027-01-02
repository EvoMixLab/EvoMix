//! What the server says about a request besides the fields that ACP has for everybody.

use agent_client_protocol::v1::schema::{Diff, RequestPermissionRequest, ToolCallContent};
use evomix_protocol::NotCompared;
use serde::Deserialize;
use serde_json::Value;

use crate::fields::{Fields, Unclear};

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Marks {
    #[serde(rename = "evomix/tool")]
    pub tool: Option<String>,
    /// Where Claude Code runs the next command.
    #[serde(rename = "evomix/cwd")]
    pub folder: Option<String>,
    /// That of the session, or a worktree.
    #[serde(rename = "evomix/workFolder")]
    pub work_folder: Option<String>,
    /// The real file or folder that it wants to read.
    #[serde(rename = "evomix/reads")]
    pub reads: Option<String>,
    /// Why nobody knows the file after the change.
    #[serde(rename = "evomix/noDiff")]
    pub not_compared: Option<NotCompared>,
    #[serde(rename = "evomix/mcpServer")]
    pub server: Option<Fields>,
    #[serde(rename = "evomix/subagent")]
    pub subagent: Option<Subagent>,
    #[serde(rename = "evomix/terminalQuestion")]
    pub is_in_terminal: bool,
}

#[derive(Deserialize)]
pub struct Subagent {
    #[serde(rename = "type")]
    pub name: String,
}

impl Marks {
    pub fn of(asked: &RequestPermissionRequest) -> Result<Self, Unclear> {
        let marks = Value::Object(asked.meta.clone().unwrap_or_default());
        serde_json::from_value(marks).map_err(|error| {
            Unclear::Incomplete(format!("EvoMix cannot read its `_meta`: {error}"))
        })
    }
}

/// The whole file before and after the change, if somebody knows it.
pub fn files(asked: &RequestPermissionRequest) -> Option<&Diff> {
    let content = asked.tool_call.fields.content.as_deref();
    content.into_iter().flatten().find_map(|item| match item {
        ToolCallContent::Diff(diff) => Some(diff),
        _ => None,
    })
}
