use std::io;
use std::path::Path;

use evomix_host::{
    AnswerError, EnvironmentError, ModelsError, NotTrusted, SendError, StartError, StoreError,
    TrustError, Unsendable,
};
use evomix_protocol::{Misfit, What};
use nsh_core::prelude::*;

/// macOS answers like this for a folder that a person has to allow in System Settings.
const NOT_PERMITTED: i32 = 1;

/// Something that a person has to know about, and can often do something about.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Problem {
    /// What has happened.
    pub code: ProblemCode,
    /// The file or folder that it is about.
    #[prop(nullable)]
    pub path: Option<String>,
    /// What the system or the agent said, in English. A folder without a reason has to be allowed in
    /// System Settings.
    #[prop(nullable)]
    pub reason: Option<String>,
    /// With `notTrusted`: the root of the Git repository around the folder, if it is another folder.
    #[prop(nullable)]
    pub repository: Option<String>,
}

/// What can go wrong between the screens and the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum ProblemCode {
    /// Another copy of EvoMix has the sessions open.
    InUse,
    /// A newer EvoMix has saved the sessions.
    Newer,
    /// The file with the sessions is broken.
    Damaged,
    /// The sessions cannot be read or saved for another reason, such as a full disk.
    Database,
    /// What an agent did could not be saved, so EvoMix has stopped it.
    Unsaved,
    /// A copy of an attachment cannot be removed, so it is still on the disk.
    AttachmentRemove,
    /// What earlier runs left in the attachments cannot be looked for, so nothing is removed.
    AttachmentLeftovers,
    /// The folder for a session cannot be opened.
    Folder,
    /// Nobody has said yes to the folder.
    NotTrusted,
    /// The identifier belongs to another message or session.
    Reused,
    /// The agent does not take that many characters.
    TooLong,
    /// The variables of the login shell cannot be read.
    Environment,
    /// An agent has not told its models.
    Models,
    /// The request is not open any more.
    Settled,
    /// The answer does not fit the request.
    Unfit,
}

impl Problem {
    /// Every problem on its way to a screen comes through here. The log gets only its code, because
    /// the rest can hold names of folders.
    pub fn new(code: ProblemCode, path: Option<&Path>, reason: Option<String>) -> Self {
        log::warn!("the app has a problem: {code:?}");
        let path = path.map(|path| path.display().to_string());
        Self {
            code,
            path,
            reason,
            repository: None,
        }
    }

    fn folder(path: &Path, reason: &io::Error) -> Self {
        let is_private = reason.raw_os_error() == Some(NOT_PERMITTED);
        let reason = (!is_private).then(|| reason.to_string());
        Self::new(ProblemCode::Folder, Some(path), reason)
    }
}

impl From<StoreError> for Problem {
    fn from(error: StoreError) -> Self {
        let (code, path, reason) = match error {
            StoreError::InUse { path } => (ProblemCode::InUse, path, None),
            StoreError::Newer { path } => (ProblemCode::Newer, path, None),
            StoreError::Damaged { path, reason } => (ProblemCode::Damaged, path, Some(reason)),
            StoreError::Failed { path, reason } => (ProblemCode::Database, path, Some(reason)),
            StoreError::NoRequest { .. } => {
                return Self::new(ProblemCode::Database, None, Some(error.to_string()));
            }
            StoreError::Unsaved(reason) => {
                let code = ProblemCode::Unsaved;
                return Self {
                    code,
                    ..(*reason).into()
                };
            }
            StoreError::Removal { path, reason } => {
                (ProblemCode::AttachmentRemove, path, Some(reason))
            }
            StoreError::Leftovers(reason) => {
                let code = ProblemCode::AttachmentLeftovers;
                return Self {
                    code,
                    ..(*reason).into()
                };
            }
        };
        Self::new(code, Some(&path), reason)
    }
}

impl From<NotTrusted> for Problem {
    fn from(asked: NotTrusted) -> Self {
        let repository = asked.repository.map(|root| root.display().to_string());
        Self {
            repository,
            ..Self::new(ProblemCode::NotTrusted, Some(&asked.folder), None)
        }
    }
}

impl From<StartError> for Problem {
    fn from(error: StartError) -> Self {
        match error {
            StartError::Folder { path, reason } => Self::folder(&path, &reason),
            StartError::NotTrusted(asked) => asked.into(),
            StartError::NotOffered(value) => value.into(),
            StartError::TooLong => Self::new(ProblemCode::TooLong, None, None),
            StartError::Reused => Self::new(ProblemCode::Reused, None, Some(error.to_string())),
            StartError::Attachments(reason) => reason.into(),
            StartError::Store(failure) => failure.into(),
        }
    }
}

impl From<SendError> for Problem {
    fn from(error: SendError) -> Self {
        match error {
            SendError::NotTrusted(asked) => asked.into(),
            // Only after a choice in the session, which the screens do not offer yet.
            SendError::AtWork => Self::new(ProblemCode::Database, None, Some(error.to_string())),
            SendError::TooLong => Self::new(ProblemCode::TooLong, None, None),
            SendError::Attachments(reason) => reason.into(),
            SendError::Reused { .. } => {
                Self::new(ProblemCode::Reused, None, Some(error.to_string()))
            }
            SendError::Store(failure) => failure.into(),
        }
    }
}

impl From<evomix_host::NotOffered> for Problem {
    /// The screens offer only models yet, and the host takes every model.
    fn from(value: evomix_host::NotOffered) -> Self {
        Self::new(ProblemCode::Database, None, Some(value.to_string()))
    }
}

impl From<Unsendable> for Problem {
    /// The screens attach nothing yet.
    fn from(reason: Unsendable) -> Self {
        Self::new(ProblemCode::Database, None, Some(reason.to_string()))
    }
}

impl From<TrustError> for Problem {
    fn from(error: TrustError) -> Self {
        match error {
            TrustError::Folder { path, reason } => Self::folder(&path, &reason),
            TrustError::Store(failure) => failure.into(),
        }
    }
}

impl From<EnvironmentError> for Problem {
    fn from(error: EnvironmentError) -> Self {
        let reason = Some(error.reason.to_string());
        Self::new(ProblemCode::Environment, Some(&error.shell), reason)
    }
}

impl From<ModelsError> for Problem {
    fn from(error: ModelsError) -> Self {
        Self::new(ProblemCode::Models, None, Some(error.reason))
    }
}

impl From<AnswerError> for Problem {
    fn from(error: AnswerError) -> Self {
        match error {
            AnswerError::Settled => Self::new(ProblemCode::Settled, None, None),
            AnswerError::Unfit(ref misfits) => {
                // A part that is too long names its question, and a reason has none.
                let is_reason =
                    |part: &Misfit| part.question.is_none() && part.what == What::TooLong;
                let code = if misfits.iter().any(is_reason) {
                    ProblemCode::TooLong
                } else {
                    ProblemCode::Unfit
                };
                Self::new(code, None, Some(error.to_string()))
            }
            AnswerError::Store(failure) => failure.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_that_is_not_open_says_which_number_it_was() {
        let problem = Problem::from(StoreError::NoRequest { number: 3 });

        assert_eq!(problem.code, ProblemCode::Database);
        assert_eq!(problem.path, None);
        assert_eq!(
            problem.reason.as_deref(),
            Some("there is no request with number 3")
        );
    }

    #[test]
    fn what_could_not_be_saved_has_a_code_of_its_own() {
        let failed = StoreError::Failed {
            path: "sessions.db".into(),
            reason: "the disk is full".to_owned(),
        };
        let read = Problem::from(failed.clone());
        assert_eq!(read.code, ProblemCode::Database);

        let unsaved = Problem::from(StoreError::Unsaved(Box::new(failed)));

        let code = ProblemCode::Unsaved;
        assert_eq!(unsaved, Problem { code, ..read });
    }

    #[test]
    fn only_a_reason_that_is_too_long_makes_the_whole_answer_too_long() {
        let unfit = |question, what| {
            let misfit = Misfit { question, what };
            Problem::from(AnswerError::Unfit(vec![misfit])).code
        };

        assert_eq!(unfit(None, What::TooLong), ProblemCode::TooLong);
        assert_eq!(unfit(Some(0), What::TooLong), ProblemCode::Unfit);
        assert_eq!(unfit(None, What::NotOffered), ProblemCode::Unfit);
    }

    #[test]
    fn a_copy_that_cannot_be_removed_has_a_code_of_its_own() {
        let removal = StoreError::Removal {
            path: "attachments/0123".into(),
            reason: "the disk is full".to_owned(),
        };
        let problem = Problem::from(removal);

        assert_eq!(problem.code, ProblemCode::AttachmentRemove);
        assert_eq!(problem.path.as_deref(), Some("attachments/0123"));
        assert_eq!(problem.reason.as_deref(), Some("the disk is full"));
    }

    #[test]
    fn leftovers_have_a_code_of_their_own() {
        let failed = StoreError::Failed {
            path: "attachments".into(),
            reason: "the folder is a symbolic link".to_owned(),
        };
        let leftovers = Problem::from(StoreError::Leftovers(Box::new(failed)));

        assert_eq!(leftovers.code, ProblemCode::AttachmentLeftovers);
        assert_eq!(leftovers.path.as_deref(), Some("attachments"));
        assert_eq!(
            leftovers.reason.as_deref(),
            Some("the folder is a symbolic link")
        );
    }
}
