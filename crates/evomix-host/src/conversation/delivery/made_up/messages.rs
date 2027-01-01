//! Messages with files, and what an agent should get for them.

use crate::message::Message;
use crate::{Attachment, AttachmentKind, MessageId, Part};

pub fn message(text: &str, names: &[&str]) -> Message {
    let attachment = |name: &&str| Attachment {
        id: (*name).to_owned(),
        kind: match *name {
            "p.png" => AttachmentKind::Picture,
            _ => AttachmentKind::File,
        },
        name: (*name).to_owned(),
        path: Some(format!("/{name}")),
        size: None,
        modified: None,
        copy: None,
    };
    Message {
        id: MessageId(String::new()),
        text: text.to_owned(),
        attachments: names.iter().map(attachment).collect(),
    }
}

/// First the pictures and then the files.
pub fn parts(attachments: &[Attachment]) -> Vec<Part> {
    let (pictures, files): (Vec<_>, Vec<_>) = attachments
        .iter()
        .map(|attachment| (attachment.kind, attachment.path.clone().unwrap_or_default()))
        .partition(|(kind, _)| *kind == AttachmentKind::Picture);
    let pictures = pictures.into_iter().map(|(_, path)| Part::Picture(path));
    let files = files.into_iter().map(|(_, path)| Part::File(path));
    pictures.chain(files).collect()
}

/// What an agent should get for these messages at once. Of equal ones in a row, it gets one.
pub fn expected(messages: &[Message]) -> Vec<Part> {
    let mut different: Vec<&Message> = Vec::new();
    for message in messages {
        let is_equal = |last: &&Message| {
            (&last.text, &last.attachments) == (&message.text, &message.attachments)
        };
        if !different.last().is_some_and(is_equal) {
            different.push(message);
        }
    }
    let mut input = Vec::new();
    for message in different {
        input.extend(parts(&message.attachments));
        match input.last_mut() {
            Some(Part::Text(before)) => *before = format!("{before}\n\n{}", message.text),
            Some(_) if message.text.is_empty() => {}
            _ => input.push(Part::Text(message.text.clone())),
        }
    }
    input
}

/// How much room this takes in a text.
pub fn length(part: &Part) -> usize {
    match part {
        Part::Text(text) => text.len(),
        // With the line break behind it.
        Part::File(path) | Part::Picture(path) => path.len() + 1,
    }
}
