//! What Claude Code tells outside a prompt: the work that it starts by itself, and the problems that
//! it reports.

use serde::Deserialize;
use serde_json::Value;

use super::ClaudeCode;
use super::failures::{self, Failure};
use crate::{Event, Step};

/// `_evomix/own_work`: work that Claude Code started by itself has started, or has ended.
#[derive(Deserialize)]
#[serde(tag = "state", rename_all = "lowercase")]
enum OwnWork {
    Started,
    Ended { error: Option<Value> },
}

/// `_evomix/problem`: what is wrong, which server it concerns, and what Claude Code says about it.
#[derive(Deserialize)]
struct Problem {
    kind: String,
    server: Option<String>,
    #[serde(default)]
    detail: String,
}

impl ClaudeCode {
    pub(super) fn own_work(&mut self, params: &Value) -> Step {
        match serde_json::from_value::<OwnWork>(params.clone()) {
            Ok(OwnWork::Started) => {
                self.own_work = true;
                Step::default()
            }
            Ok(OwnWork::Ended { error }) if self.own_work => {
                self.own_work = false;
                let step = error.map_or_else(Step::default, |error| ended_with(&error));
                self.close(step)
            }
            // The work may have ended with a problem already, and the same end is not reported twice.
            Ok(OwnWork::Ended { .. }) => Step::default(),
            Err(error) => unreadable(&error),
        }
    }

    pub(super) fn problem(&mut self, params: &Value) -> Step {
        match serde_json::from_value::<Problem>(params.clone()) {
            Ok(problem) => {
                if matches!(problem.kind.as_str(), "agent_ended" | "hook_fault") {
                    self.own_work = false;
                }
                let server = problem.server.as_deref();
                let (reason, start_again) =
                    failures::problem(&problem.kind, server, &problem.detail);
                let mut step = Step {
                    start_again,
                    ..Step::default()
                };
                if problem.kind == "agent_ended" && !self.prompts.is_empty() {
                    self.end = Some(reason);
                } else {
                    step.events.push(Event::Failed(reason));
                }
                self.close(step)
            }
            Err(error) => unreadable(&error),
        }
    }
}

/// The work ended with the error of a prompt, which says the same as it does there.
fn ended_with(error: &Value) -> Step {
    let (reason, start_again) = failures::turn(&Failure::read(error));
    Step {
        events: vec![Event::Failed(reason)],
        start_again,
        ..Step::default()
    }
}

fn unreadable(error: &serde_json::Error) -> Step {
    let reason = failures::unreadable_notice(&error.to_string());
    Step {
        events: vec![Event::Failed(reason)],
        ..Step::default()
    }
}
