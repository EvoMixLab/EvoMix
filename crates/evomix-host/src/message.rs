use evomix_protocol::{Attachment, AttachmentKind, Event, MessageId};

use crate::attachments::Files;
use crate::{SendError, Unsendable};

/// How many attachments an agent gets at once.
pub(crate) const MOST_ATTACHMENTS: usize = 50;

/// How many bytes the pictures have together that an agent gets at once.
const LARGEST_PICTURES: u64 = 100_000_000;

/// A message from a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Message {
    pub id: MessageId,
    pub text: String,
    pub attachments: Vec<Attachment>,
}

impl Message {
    /// The identifiers of what is attached.
    pub fn names(&self) -> Vec<String> {
        let names = self.attachments.iter();
        names.map(|attachment| attachment.id.clone()).collect()
    }

    /// Whether an agent would get the same twice.
    pub fn says_the_same(&self, other: &Self) -> bool {
        self.text == other.text && self.attachments == other.attachments
    }
}

impl From<Message> for Event {
    fn from(message: Message) -> Self {
        let Message {
            id,
            text,
            attachments,
        } = message;
        Self::Message {
            id,
            text,
            attachments,
        }
    }
}

/// A message as the app sends it.
pub(crate) struct Draft {
    pub id: MessageId,
    pub text: String,
    /// The identifiers of what is attached.
    pub attachments: Vec<String>,
}

/// How much an agent gets at once.
#[derive(Clone, Copy)]
pub(crate) struct Load {
    characters: usize,
    attachments: usize,
    pictures: u64,
}

impl Load {
    pub fn of(message: &Message, files: &Files) -> Self {
        let attachments = &message.attachments;
        let paths = attachments.iter().map(|it| files.characters(it));
        let pictures = attachments
            .iter()
            .filter(|it| it.kind == AttachmentKind::Picture)
            .filter_map(|picture| picture.size);
        Self {
            characters: message.text.chars().count() + paths.sum::<usize>(),
            attachments: attachments.len(),
            pictures: pictures.sum(),
        }
    }

    /// With another message below, after an empty line.
    pub fn with(self, other: Self) -> Self {
        Self {
            characters: self.characters + 2 + other.characters,
            attachments: self.attachments + other.attachments,
            pictures: self.pictures + other.pictures,
        }
    }

    /// Fails if it is too much for an agent that takes this many characters.
    pub fn check(self, longest_text: usize) -> Result<(), SendError> {
        if self.characters > longest_text {
            Err(SendError::TooLong)
        } else if self.attachments > MOST_ATTACHMENTS {
            Err(Unsendable::TooMany.into())
        } else if self.pictures > LARGEST_PICTURES {
            Err(Unsendable::TooLarge.into())
        } else {
            Ok(())
        }
    }
}
