//! What an agent waits for, for TypeScript. Objects cannot be unions there, so a request has every
//! field.

mod files;
mod read;
#[cfg(test)]
mod tests;

use nsh_core::prelude::*;

use crate::address::Address;
use crate::exact::Exact;
use crate::problem::Problem;
use crate::request_line::RequestTopic;

/// A request as the panel shows it.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct OpenRequest {
    /// What it is about.
    pub topic: RequestTopic,
    /// The name of the subagent that asks.
    #[prop(nullable)]
    pub subagent: Option<Exact>,
    /// Why the agent asks, in its own words.
    #[prop(nullable)]
    pub reason: Option<Exact>,
    /// The ways to refuse.
    pub refusals: Refusals,
    /// The command, the input for a program, the files to read, or the plan.
    #[prop(nullable)]
    pub text: Option<Exact>,
    /// The plan as Markdown, if that hides and changes nothing of it.
    #[prop(nullable)]
    pub markdown: Option<String>,
    /// Where a command runs.
    #[prop(nullable)]
    pub folder: Option<Exact>,
    /// The shell that runs a command.
    #[prop(nullable)]
    pub shell: Option<Exact>,
    /// The program that gets an input, or the file of a plan.
    #[prop(nullable)]
    pub target: Option<Exact>,
    /// The web page, or the computer to connect to.
    #[prop(nullable)]
    pub address: Option<Address>,
    /// How a connection is made, such as "https".
    #[prop(nullable)]
    pub protocol: Option<Exact>,
    /// The MCP server that has the tool.
    #[prop(nullable)]
    pub server: Option<Exact>,
    /// The name of a tool.
    #[prop(nullable)]
    pub tool: Option<Exact>,
    /// What the server says about its tool.
    #[prop(nullable)]
    pub about: Option<Exact>,
    /// What a tool gets.
    pub input: Vec<Detail>,
    /// What the agent could do beyond what it may do anyway.
    pub rights: Vec<Right>,
    /// The changes to files.
    pub files: Vec<FileChange>,
    /// Everything else that the agent has said about it.
    pub details: Vec<Detail>,
    /// What the person can allow for the session.
    pub offers: Vec<Offer>,
    /// Whether the offers count for nobody but the subagent.
    pub only_subagent: bool,
}

/// The ways to refuse that a request takes.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Refusals {
    /// The agent ends its turn and waits for a message.
    pub ends_turn: bool,
    /// The agent goes on, and learns only that it was refused.
    pub goes_on: bool,
    /// The agent goes on with a reason.
    pub with_reason: bool,
}

/// Reading, writing or the network.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Right {
    /// What it allows.
    pub kind: RightKind,
    /// Where. The network has no place.
    #[prop(nullable)]
    pub place: Option<PlaceKind>,
    /// The path, the pattern or the agent's own name of the place, if it has one.
    #[prop(nullable)]
    pub name: Option<Exact>,
}

/// What a right allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum RightKind {
    /// Reading there.
    Read,
    /// Writing there.
    Write,
    /// Neither of them.
    Closed,
    /// Using the network.
    Network,
}

/// Where a right counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum PlaceKind {
    /// A file, or a folder with everything in it.
    Path,
    /// Every path that matches it.
    Pattern,
    /// Everything on this computer.
    WholeDisk,
    /// What belongs to the system.
    SystemFiles,
    /// The project, or a folder in it.
    Project,
    /// The folders for temporary files.
    Temporary,
    /// One that only the agent knows.
    Other,
}

/// What the agent wants to do with a file.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct FileChange {
    /// Which file it is.
    pub path: Exact,
    /// What happens to it.
    pub kind: FileKind,
    /// Where it is moved.
    #[prop(nullable)]
    pub to: Option<Exact>,
    /// Where the place it is moved to really leads, if there is a symbolic link on the way.
    #[prop(nullable)]
    pub to_leads_to: Option<Exact>,
    /// Where the path really leads, if there is a symbolic link on the way.
    #[prop(nullable)]
    pub leads_to: Option<Exact>,
    /// Whether it is outside the folder of the session.
    pub is_outside: bool,
    /// The changed parts as a unified diff.
    pub difference: Exact,
    /// How many lines are new.
    pub added: f64,
    /// How many lines are gone.
    pub removed: f64,
    /// Why the change could not be compared with the file.
    #[prop(nullable)]
    pub not_compared: Option<NotCompared>,
}

/// What happens to a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum FileKind {
    /// It is new.
    Create,
    /// Its content changes.
    Change,
    /// All of its content goes, and nobody could compare the two.
    Replace,
    /// It is deleted.
    Delete,
    /// It gets another path.
    Move,
}

/// Why a change could not be compared with its file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum NotCompared {
    /// The file is too large.
    TooBig,
    /// The file is not text.
    NotText,
    /// The text that should be replaced is not in the file.
    NotFound,
    /// The file could not be read.
    NotReadable,
    /// Nobody knows exactly what the agent makes out of the file.
    Unclear,
}

/// Something that the agent passes on with what it wants to do.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Detail {
    /// The name that the agent uses for it.
    pub name: Exact,
    /// What it says.
    pub value: Exact,
}

/// Something that the person can allow for the rest of the session.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Offer {
    /// What it covers.
    pub kind: OfferKind,
    /// The rules or the folders. For the same command, the only folder where it counts.
    pub texts: Vec<Exact>,
    /// The commands that belong to all changes of files.
    pub commands: Vec<Exact>,
}

/// What an offer covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum OfferKind {
    /// Exactly this command.
    SameCommand,
    /// More changes to these files.
    SameFiles,
    /// The same computer or site.
    SameAddress,
    /// This tool with any input.
    SameTool,
    /// These rights.
    SameRights,
    /// Everything that matches these rules.
    Rules,
    /// All changes to files in these folders.
    FileChanges,
    /// Reading in these folders.
    Folders,
    /// These folders count like the one of the session.
    MoreFolders,
}

/// One request, or why it cannot be read.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct ReadRequest {
    /// The request.
    #[prop(nullable)]
    pub request: Option<OpenRequest>,
    /// Why there is none.
    #[prop(nullable)]
    pub problem: Option<Problem>,
}

/// What the person has decided.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Answer {
    /// Whether the agent may do it.
    pub kind: AnswerKind,
    /// The places of the offers that count as well. Without one, a yes counts once.
    pub grants: Vec<f64>,
    /// What the agent should do instead.
    #[prop(nullable)]
    pub reason: Option<String>,
    /// Whether the agent goes on with its turn after a refusal.
    pub goes_on: bool,
}

/// A yes or a no.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum AnswerKind {
    /// The agent may do it.
    Allow,
    /// The agent must not do it.
    Refuse,
}
