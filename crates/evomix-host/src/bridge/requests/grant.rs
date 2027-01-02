//! What a person can allow for the session: everything that Claude Code suggests.

use std::path::Path;

use agent_client_protocol::v1::schema::PermissionOption;
use evomix_protocol::{Action, Grant};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::acp::permissions::{ALLOW_EDITS, ALLOW_FOLDER, ALLOW_SESSION, SUGGESTION_META_KEY};

/// Claude Code reads paths in a rule like the lines of `.gitignore`, where these have a meaning.
const SIGNS: [char; 5] = ['*', '?', '[', ']', '\\'];

/// What Claude Code also runs without asking, once all changes to files are allowed.
const COMMANDS: [&str; 7] = ["mkdir", "touch", "rm", "rmdir", "mv", "cp", "sed"];

/// A grant, and the option of the server that gives it.
pub struct Offer {
    pub grant: Grant,
    pub option: String,
}

/// Where the permissions of the session count.
pub struct Folders {
    /// The folder of the session, and those that people have added.
    lasting: Vec<String>,
    /// Where Claude Code works now, if that is somewhere else, such as a worktree.
    current: Vec<String>,
}

impl Folders {
    pub fn new(lasting: Vec<String>, places: impl IntoIterator<Item = String>) -> Self {
        let mut current = Vec::new();
        for place in places {
            if !is_in(&lasting, &place) && !is_in(&current, &place) {
                current.push(place);
            }
        }
        Self { lasting, current }
    }
}

fn is_in(folders: &[String], place: &str) -> bool {
    let mut folders = folders.iter();
    folders.any(|folder| Path::new(place).starts_with(folder))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Update {
    #[serde(rename = "type")]
    kind: String,
    behavior: String,
    destination: String,
    rules: Vec<Rule>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Rule {
    tool_name: String,
    rule_content: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Addition {
    #[serde(rename = "type")]
    kind: String,
    destination: String,
    directories: Vec<String>,
}

/// Leaves out whatever EvoMix cannot show. `tool` is the one that Claude Code wants to use.
pub fn read(
    options: &[PermissionOption],
    tool: &str,
    action: &Action,
    folders: &Folders,
) -> Vec<Offer> {
    let offers = options.iter().filter_map(|option| {
        let suggestion = option.meta.as_ref()?.get(SUGGESTION_META_KEY)?;
        let option = option.option_id.0.as_ref();
        let grant = match option {
            ALLOW_SESSION => rules(suggestion, tool, action),
            ALLOW_EDITS => all_edits(suggestion, folders),
            ALLOW_FOLDER => more_folders(suggestion, folders),
            _ => None,
        };
        Some(Offer {
            grant: grant?,
            option: option.to_owned(),
        })
    });
    offers.collect()
}

fn all_edits(suggestion: &Value, folders: &Folders) -> Option<Grant> {
    let expected = json!([{"type": "setMode", "mode": "acceptEdits", "destination": "session"}]);
    (*suggestion == expected).then(|| Grant::FileChanges {
        folders: [&folders.lasting[..], &folders.current[..]].concat(),
        commands: COMMANDS.map(str::to_owned).to_vec(),
    })
}

/// Only if it changes something now.
fn more_folders(suggestion: &Value, known: &Folders) -> Option<Grant> {
    let additions = Vec::<Addition>::deserialize(suggestion).ok()?;
    let is_added = |one: &Addition| one.kind == "addDirectories" && one.destination == "session";
    let is_all_added = additions.iter().all(is_added);
    let folders = additions.into_iter().flat_map(|one| one.directories);
    // In a worktree, the folder of the session does not count until Claude Code goes back.
    let is_away = !known.current.is_empty();
    let folders: Vec<_> = folders
        .filter(|folder| is_away || !is_in(&known.lasting, folder))
        .collect();
    let is_new = folders.iter().any(|folder| !is_in(&known.current, folder));
    (is_all_added && is_new).then_some(Grant::MoreFolders(folders))
}

fn rules(suggestion: &Value, tool: &str, action: &Action) -> Option<Grant> {
    let updates = Vec::<Update>::deserialize(suggestion).ok()?;
    if !updates.iter().all(Update::allows_for_the_session) {
        return None;
    }
    let rules: Vec<Rule> = updates
        .into_iter()
        .flat_map(|update| update.rules)
        .collect();
    // Claude Code also goes by where a link leads, so it would ask for the same place again.
    if let Action::Read(place) = action
        && rules.iter().all(|rule| rule.misses(place))
    {
        return None;
    }
    let in_words = match rules.as_slice() {
        [] => return None,
        [rule] => rule.in_words(tool, action),
        _ => None,
    };
    Some(in_words.unwrap_or_else(|| Grant::Rules(rules.iter().map(Rule::text).collect())))
}

impl Update {
    fn allows_for_the_session(&self) -> bool {
        self.kind == "addRules" && self.behavior == "allow" && self.destination == "session"
    }
}

impl Rule {
    /// As people write it in the settings of Claude Code.
    fn text(&self) -> String {
        match &self.rule_content {
            Some(content) => format!("{}({content})", self.tool_name),
            None => self.tool_name.clone(),
        }
    }

    /// Only if it is certain that the rule does not cover the place.
    fn misses(&self, place: &str) -> bool {
        let folder = self.rule_content.as_deref().and_then(folder_of);
        folder.is_some_and(|folder| !Path::new(place).starts_with(folder))
    }

    /// Only if it is certain what the rule covers.
    fn in_words(&self, tool: &str, action: &Action) -> Option<Grant> {
        match (
            self.tool_name.as_str(),
            self.rule_content.as_deref(),
            action,
        ) {
            ("Bash", Some(content), Action::Command { command, .. }) => {
                let is_same = content == command && !content.contains('*');
                is_same.then_some(Grant::SameCommand { folder: None })
            }
            (name, None, Action::Tool { .. }) => (name == tool).then_some(Grant::SameTool),
            ("Read", Some(content), _) => {
                folder_of(content).map(|folder| Grant::Folders(vec![folder]))
            }
            ("WebFetch", Some(content), Action::Fetch { address }) => {
                let host = content.strip_prefix("domain:")?;
                is_host_of(host, address).then_some(Grant::SameAddress)
            }
            _ => None,
        }
    }
}

/// `//home/notes/**` is everything in `/home/notes`.
fn folder_of(content: &str) -> Option<String> {
    let folder = content.strip_prefix("//")?.strip_suffix("/**")?;
    (!folder.is_empty() && !folder.contains(SIGNS)).then(|| format!("/{folder}"))
}

/// Only for plain addresses. The rule covers every port, and programs do not agree on the host of other
/// addresses.
fn is_host_of(host: &str, address: &str) -> bool {
    let schemes = ["https://", "http://"];
    let rest = schemes
        .iter()
        .find_map(|scheme| address.strip_prefix(scheme));
    let named = rest.and_then(|rest| rest.split(['/', '?', '#']).next());
    let is_plain = |letter: char| letter.is_ascii_alphanumeric() || letter == '-' || letter == '.';
    !host.is_empty()
        && host.chars().all(is_plain)
        && named.is_some_and(|named| named.eq_ignore_ascii_case(host))
}
