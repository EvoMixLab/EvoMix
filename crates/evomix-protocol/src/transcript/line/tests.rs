mod answers;
mod topics;

use super::*;
use crate::{Approval, EditKind, FileEdit, Refusals};

fn owned(text: &str) -> String {
    text.to_owned()
}

fn asked(about: About) -> (RequestLine, Asked) {
    let request = Request {
        subagent: Some(owned("Explore")),
        call: None,
        reason: None,
        refusals: Refusals::default(),
        about,
    };
    line(7, request)
}

fn approval(action: Action) -> About {
    About::Approval(Approval {
        action,
        details: Vec::new(),
        grants: Vec::new(),
        only_subagent: false,
    })
}

fn files(edits: &[(&str, EditKind)]) -> About {
    let edits = edits.iter().map(|(path, kind)| FileEdit {
        path: owned(path),
        leads_to: None,
        is_outside: false,
        kind: kind.clone(),
        difference: String::new(),
        not_compared: None,
    });
    approval(Action::Files(edits.collect()))
}

fn questions(texts: &[&str]) -> About {
    let questions = texts
        .iter()
        .map(|text| question(text, Input::YesNo { preset: None }));
    About::Questions {
        server: None,
        message: Some(owned("Before I begin")),
        questions: questions.collect(),
    }
}

fn question(text: &str, input: Input) -> Question {
    Question {
        title: None,
        text: owned(text),
        is_needed: false,
        input,
    }
}

/// A request that offers one permission and the questions given.
fn offer(questions: Vec<Question>) -> Asked {
    Asked {
        grants: vec![Grant::SameFiles],
        only_subagent: false,
        questions,
    }
}
