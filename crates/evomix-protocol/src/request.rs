//! What an agent asks a person, and what people answer.

mod answer;
mod misfit;
mod question;
#[cfg(test)]
mod tests;

use std::ops::Not;

use serde::{Deserialize, Serialize};

pub use answer::{Answer, Value, Why};
pub use misfit::{Misfit, What};
pub use question::{Choice, Input, Limits, Question};

/// Something that an agent asks a person. The agent waits for the answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// The name of the one that asks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subagent: Option<String>,
    /// The tool call that waits for the answer, by its identifier in `ToolStarted`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub call: Option<String>,
    /// Why the agent asks, in its own words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub refusals: Refusals,
    pub about: About,
}

/// The ways to refuse that a request takes. Only `Terminal` has none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusals {
    /// The agent ends its turn and waits for a message.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub ends_turn: bool,
    /// The agent goes on, and learns only that it was refused.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub goes_on: bool,
    /// The agent goes on with a reason.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub with_reason: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum About {
    Approval(Approval),
    /// One form. `server` is the MCP server that asks, if it is not the agent.
    Questions {
        #[serde(skip_serializing_if = "Option::is_none")]
        server: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        questions: Vec<Question>,
    },
    /// An MCP server wants the person to do something on a web page.
    Page {
        server: String,
        message: String,
        address: String,
    },
    /// Only the agent's terminal shows what it is about, and takes the answer.
    Terminal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approval {
    pub action: Action,
    /// Everything else that the agent passes on with the action, under the names that it uses.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<Detail>,
    /// What the person can allow for this session.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub grants: Vec<Grant>,
    /// The grants count only for the subagent that asks.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub only_subagent: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detail {
    pub name: String,
    pub value: String,
}

/// What an agent wants to do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Action {
    Command {
        command: String,
        folder: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        shell: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        rights: Vec<Right>,
    },
    /// Text for a program that runs already.
    Input {
        text: String,
        program: String,
    },
    Files(Vec<FileEdit>),
    Read(String),
    Fetch {
        address: String,
    },
    Connect {
        host: String,
        protocol: String,
    },
    Tool {
        #[serde(skip_serializing_if = "Option::is_none")]
        server: Option<String>,
        name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        about: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        input: Vec<Detail>,
    },
    Rights(Vec<Right>),
    Plan {
        text: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        file: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEdit {
    pub path: String,
    /// Where the path really leads, if there is a symbolic link on the way.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub leads_to: Option<String>,
    /// Outside the folder of the session.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub is_outside: bool,
    pub kind: EditKind,
    /// The changed parts of a unified diff, with three lines around each change. Without a line that
    /// begins with `@@`, nobody knows where in the file it is.
    pub difference: String,
    /// Why the change could not be compared with the file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_compared: Option<NotCompared>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum EditKind {
    Create,
    Change,
    /// All that is in the file goes, and nobody could compare the two.
    Replace,
    Delete,
    Move {
        to: String,
        /// Where the destination really leads, if there is a symbolic link on the way.
        #[serde(skip_serializing_if = "Option::is_none")]
        leads_to: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotCompared {
    TooBig,
    NotText,
    NotFound,
    NotReadable,
    /// Nobody knows exactly what the agent makes out of this file.
    Unclear,
}

/// Reading, writing or the network, beyond what the agent may do anyway.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Right {
    Read(Place),
    Write(Place),
    /// Neither of them.
    Closed(Place),
    Network,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Place {
    Path(String),
    /// Every path that matches it, such as `*.env`.
    Pattern(String),
    WholeDisk,
    SystemFiles,
    /// The project, or this folder in it.
    Project {
        #[serde(skip_serializing_if = "Option::is_none")]
        folder: Option<String>,
    },
    Temporary,
    /// One that EvoMix does not know, as the agent names it.
    Other(String),
}

/// Something that a person can allow for the rest of the session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Grant {
    /// Exactly this command. With a folder: only there.
    SameCommand {
        #[serde(skip_serializing_if = "Option::is_none")]
        folder: Option<String>,
    },
    SameFiles,
    SameAddress,
    SameTool,
    SameRights,
    /// Rules in the agent's own form, such as `Bash(npm run test:*)`.
    Rules(Vec<String>),
    /// All changes to files in the folders of the session, and the commands that belong to them.
    FileChanges {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        folders: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        commands: Vec<String>,
    },
    /// Reading in these folders.
    Folders(Vec<String>),
    /// From now on, these folders count like the one of the session, for reading and for changes.
    MoreFolders(Vec<String>),
}
