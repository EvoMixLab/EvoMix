use std::io;
use std::path::Path;

use evomix_host::{
    AnswerError, AttachError, EnvironmentError, ModelsError, NotTrusted, SendError, StartError,
    StoreError, TrustError, Uncleaned, Unsendable,
};
use evomix_protocol::{Misfit, What};
use nsh_core::prelude::*;

/// macOS answers like this for a file or folder that a person has to allow in System Settings.
const NOT_PERMITTED: i32 = 1;

/// Something that a person has to know about, and can often do something about.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Problem {
    /// What has happened.
    pub code: ProblemCode,
    /// The file or folder that it is about.
    #[prop(nullable)]
    pub path: Option<String>,
    /// What the system or the agent said, in English. A file or folder without a reason has to be
    /// allowed in System Settings.
    #[prop(nullable)]
    pub reason: Option<String>,
    /// With `notTrusted`: the root of the Git repository around the folder, if it is another folder.
    #[prop(nullable)]
    pub repository: Option<String>,
    /// With a message: the attachment that the problem is about, if it is one.
    #[prop(nullable)]
    pub attachment: Option<String>,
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
    /// Nothing is at the path of the file that is to be added.
    AttachmentMissing,
    /// The file cannot be opened or read.
    AttachmentAccess,
    /// The disk does not answer in time, so EvoMix stopped waiting for the file.
    AttachmentSlow,
    /// It is neither a file nor a folder that can be attached, such as a whole disk.
    AttachmentKind,
    /// Its path has characters that cannot be passed on to an agent.
    AttachmentName,
    /// A picture or a file is too large to be added.
    AttachmentLarge,
    /// A picture cannot be read, so it is damaged.
    AttachmentDamaged,
    /// A message has more attachments than it can have.
    AttachmentCount,
    /// The pictures of a message are too large together.
    AttachmentTotal,
    /// A copy of the attachment cannot be written, or its record cannot be saved.
    AttachmentStore,
    /// The folder of the copies is a symbolic link, which EvoMix does not follow.
    AttachmentLink,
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
            attachment: None,
        }
    }

    fn folder(path: &Path, reason: &io::Error) -> Self {
        let reason = (!is_private(reason)).then(|| reason.to_string());
        Self::new(ProblemCode::Folder, Some(path), reason)
    }

    /// A file that could not be added to a message. `name` is what the screens show of it.
    pub fn adding(name: &str, error: AttachError) -> Self {
        let code = code_of(&error);
        // macOS gives a refused file no useful reason, so the sentence about System Settings shows.
        let reason = match &error {
            AttachError::Access(cause) if is_private(cause) => None,
            _ => Some(error.to_string()),
        };
        Self::new(code, Some(Path::new(name)), reason)
    }
}

fn is_private(cause: &io::Error) -> bool {
    cause.raw_os_error() == Some(NOT_PERMITTED)
}

fn code_of(error: &AttachError) -> ProblemCode {
    match error {
        AttachError::Missing => ProblemCode::AttachmentMissing,
        AttachError::Access(_) => ProblemCode::AttachmentAccess,
        AttachError::Slow => ProblemCode::AttachmentSlow,
        AttachError::Kind => ProblemCode::AttachmentKind,
        AttachError::Name => ProblemCode::AttachmentName,
        AttachError::LargePicture | AttachError::LargeData => ProblemCode::AttachmentLarge,
        AttachError::Damaged => ProblemCode::AttachmentDamaged,
        AttachError::Copy(_) | AttachError::Store(_) => ProblemCode::AttachmentStore,
        AttachError::Link => ProblemCode::AttachmentLink,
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
            SendError::TooLong => Self::new(ProblemCode::TooLong, None, None),
            SendError::Attachments(reason) => reason.into(),
            SendError::Reused { .. } => {
                Self::new(ProblemCode::Reused, None, Some(error.to_string()))
            }
            SendError::Store(failure) => failure.into(),
        }
    }
}

impl From<Unsendable> for Problem {
    fn from(unsendable: Unsendable) -> Self {
        let text = unsendable.to_string();
        match unsendable {
            Unsendable::TooMany => Self::new(ProblemCode::AttachmentCount, None, Some(text)),
            Unsendable::TooLarge => Self::new(ProblemCode::AttachmentTotal, None, Some(text)),
            Unsendable::One { id, reason } => Self {
                attachment: Some(id),
                ..Self::new(code_of(&reason), None, Some(text))
            },
        }
    }
}

impl From<Uncleaned> for Problem {
    fn from(uncleaned: Uncleaned) -> Self {
        Self {
            attachment: uncleaned.attachment,
            ..Self::from(uncleaned.reason)
        }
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

    #[test]
    fn a_file_that_cannot_be_added_is_named_with_its_code() {
        let problem = Problem::adding("movie.mov", AttachError::LargePicture);

        assert_eq!(problem.code, ProblemCode::AttachmentLarge);
        assert_eq!(problem.path.as_deref(), Some("movie.mov"));
        assert_eq!(problem.attachment, None);
    }

    #[test]
    fn every_way_of_failing_to_add_has_a_code() {
        let codes = [
            (AttachError::Missing, ProblemCode::AttachmentMissing),
            (
                AttachError::Access(io::Error::other("denied")),
                ProblemCode::AttachmentAccess,
            ),
            (AttachError::Slow, ProblemCode::AttachmentSlow),
            (AttachError::Kind, ProblemCode::AttachmentKind),
            (AttachError::Name, ProblemCode::AttachmentName),
            (AttachError::LargePicture, ProblemCode::AttachmentLarge),
            (AttachError::LargeData, ProblemCode::AttachmentLarge),
            (AttachError::Damaged, ProblemCode::AttachmentDamaged),
            (
                AttachError::Copy(io::Error::other("disk is full")),
                ProblemCode::AttachmentStore,
            ),
            (AttachError::Link, ProblemCode::AttachmentLink),
            (
                AttachError::Store(StoreError::Failed {
                    path: "sessions.db".into(),
                    reason: "the disk is full".to_owned(),
                }),
                ProblemCode::AttachmentStore,
            ),
        ];
        for (error, code) in codes {
            assert_eq!(Problem::adding("a.png", error).code, code);
        }
    }

    #[test]
    fn too_many_attachments_have_neither_a_path_nor_an_attachment() {
        let problem = Problem::from(SendError::Attachments(Unsendable::TooMany));

        assert_eq!(problem.code, ProblemCode::AttachmentCount);
        assert_eq!(problem.path, None);
        assert_eq!(problem.attachment, None);
    }

    #[test]
    fn pictures_too_large_together_have_a_code_and_no_attachment() {
        let problem = Problem::from(StartError::Attachments(Unsendable::TooLarge));

        assert_eq!(problem.code, ProblemCode::AttachmentTotal);
        assert_eq!(problem.attachment, None);
    }

    #[test]
    fn an_attachment_that_cannot_be_sent_is_named_by_its_identifier() {
        let reason = Unsendable::One {
            id: "0123".to_owned(),
            reason: AttachError::Damaged,
        };
        let problem = Problem::from(SendError::Attachments(reason));

        assert_eq!(problem.code, ProblemCode::AttachmentDamaged);
        assert_eq!(problem.attachment.as_deref(), Some("0123"));
    }

    #[test]
    fn a_file_that_macos_refuses_has_no_reason_so_the_sentence_about_settings_shows() {
        let refused = io::Error::from_raw_os_error(NOT_PERMITTED);
        let problem = Problem::adding("spec.pdf", AttachError::Access(refused));

        assert_eq!(problem.code, ProblemCode::AttachmentAccess);
        assert_eq!(problem.reason, None);
    }

    #[test]
    fn a_file_that_cannot_be_opened_for_another_reason_says_why() {
        let denied = io::Error::other("denied");
        let problem = Problem::adding("spec.pdf", AttachError::Access(denied));

        assert_eq!(
            problem.reason.as_deref(),
            Some("it cannot be opened: denied")
        );
    }
}
