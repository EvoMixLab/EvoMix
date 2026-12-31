use evomix_protocol::{Attachment, Event, MessageId};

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
