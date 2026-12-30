//! What the message pairing gives out: the text of `agent_message_chunk`s and withdrawals.

/// One `agent_message_chunk` the session sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Outgoing {
    pub(crate) message_id: String,
    pub(crate) text: String,
    /// Claude Code took the message back: the chunk is empty and carries `evomix/withdrawn`.
    pub(crate) withdrawn: bool,
}

pub(crate) fn chunk(message_id: &str, text: &str) -> Outgoing {
    Outgoing {
        message_id: message_id.to_owned(),
        text: text.to_owned(),
        withdrawn: false,
    }
}

pub(crate) fn withdrawn(message_id: &str) -> Outgoing {
    Outgoing {
        message_id: message_id.to_owned(),
        text: String::new(),
        withdrawn: true,
    }
}
