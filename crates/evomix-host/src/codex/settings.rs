//! What a person chose for Codex, and what Codex says that it works with.

use std::mem;

use serde_json::Value;

use super::notice::is_about_another;
use crate::{Choices, Counts, Mode, UsedMode, Uses};

/// The modes of Codex: when it asks, what its sandbox allows, and how its answers name that sandbox.
const MODES: [(Mode, &str, &str, &str); 3] = [
    (Mode::ReadOnly, "on-request", "read-only", "readOnly"),
    (
        Mode::Auto,
        "on-request",
        "workspace-write",
        "workspaceWrite",
    ),
    (
        Mode::FullAccess,
        "never",
        "danger-full-access",
        "dangerFullAccess",
    ),
];

/// Who is asked. Codex can also let another agent of its own decide.
pub const PERSON: &str = "user";

#[derive(Default)]
pub struct Settings {
    pub chosen: Choices,
    /// What the thread has.
    uses: Uses,
    /// The model that gives this answer in place of the one that the thread has.
    other_model: Option<String>,
    told: Uses,
    /// The next text comes with another choice, and the list forgets then what was told.
    is_forgotten: bool,
}

impl Settings {
    pub fn new(chosen: Choices) -> Self {
        Self {
            chosen,
            ..Self::default()
        }
    }

    /// Takes other choices, unless Codex has to start again for them.
    pub fn choose(&mut self, choices: &Choices) -> Counts {
        // Codex can have changed its mode by itself.
        let has_mode = match (choices.mode, &self.uses.mode) {
            (Some(mode), Some(used)) => *used == UsedMode::Known(mode),
            (mode, _) => mode == self.chosen.mode,
        };
        if !has_mode {
            return Counts::AfterNewStart;
        }
        self.chosen.clone_from(choices);
        let Uses { model, effort, .. } = &self.uses;
        let mut pairs = [(&choices.model, model), (&choices.effort, effort)].into_iter();
        self.is_forgotten = !pairs.all(|(chosen, used)| chosen.is_none() || chosen == used);
        if self.is_forgotten {
            Counts::WithNextText
        } else {
            Counts::Already
        }
    }

    /// A text goes out with the chosen model and effort. After another choice, it begins an answer of its own.
    pub fn sent(&mut self) {
        if mem::take(&mut self.is_forgotten) {
            self.told = Uses::default();
            self.other_model = None;
        }
    }

    /// Reads the answer to the request that opens the thread. These functions return what Codex works with,
    /// if that is news.
    pub fn opened(&mut self, answer: &Value) -> Option<Box<Uses>> {
        self.uses = Uses {
            mode: used_mode(answer, &answer["sandbox"]),
            model: text(&answer["model"]),
            effort: text(&answer["reasoningEffort"]),
        };
        self.news()
    }

    /// Codex has accepted a text that came with the chosen model and effort.
    pub fn accepted(&mut self) -> Option<Box<Uses>> {
        let Choices { model, effort, .. } = &self.chosen;
        self.uses.model = model.clone().or(self.uses.model.take());
        self.uses.effort = effort.clone().or(self.uses.effort.take());
        self.news()
    }

    pub fn notice(
        &mut self,
        method: &str,
        params: &Value,
        thread: Option<&str>,
    ) -> Option<Box<Uses>> {
        if !matches!(
            method,
            "thread/settings/updated" | "model/rerouted" | "turn/started"
        ) || is_about_another(thread, params)
        {
            return None;
        }
        match method {
            "thread/settings/updated" => {
                let settings = &params["threadSettings"];
                self.uses = Uses {
                    mode: used_mode(settings, &settings["sandboxPolicy"]),
                    model: text(&settings["model"]),
                    effort: text(&settings["effort"]),
                };
            }
            "model/rerouted" => self.other_model = text(&params["toModel"]),
            _ => self.other_model = None,
        }
        self.news()
    }

    fn news(&mut self) -> Option<Box<Uses>> {
        let other = self.other_model.clone();
        let uses = Uses {
            model: other.or_else(|| self.uses.model.clone()),
            ..self.uses.clone()
        };
        if uses == self.told {
            return None;
        }
        self.told.clone_from(&uses);
        Some(Box::new(uses))
    }
}

/// When Codex asks in this mode, and what its sandbox allows. Nothing for a mode of another agent.
pub fn policies(mode: Mode) -> Option<(&'static str, &'static str)> {
    let mut modes = MODES.into_iter();
    modes.find_map(|(known, asks, allows, _)| (known == mode).then_some((asks, allows)))
}

/// Which mode these settings of Codex are.
fn used_mode(settings: &Value, sandbox: &Value) -> Option<UsedMode> {
    let asks = &settings["approvalPolicy"];
    if asks.is_null() {
        return None;
    }
    // With a permission profile of the person, the sandbox is only the one that comes closest.
    let profile = settings["activePermissionProfile"]["id"].as_str();
    let is_own = profile.is_some_and(|name| !name.starts_with(':'));
    if is_own || settings["approvalsReviewer"] != PERSON {
        return Some(UsedMode::Own);
    }
    let mut modes = MODES.into_iter();
    let known = modes.find(|(_, policy, _, allows)| asks == policy && sandbox["type"] == *allows);
    Some(known.map_or(UsedMode::Own, |(mode, ..)| UsedMode::Known(mode)))
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(ToOwned::to_owned)
}
