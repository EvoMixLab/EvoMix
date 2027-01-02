//! What a conversation shows of an attachment, for TypeScript.

use evomix_protocol as protocol;
use nsh_core::prelude::*;

/// Something that a person has added to a message.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Attachment {
    /// The identifier, which also names the folder of its copy.
    pub id: String,
    /// What it is.
    pub kind: AttachmentKind,
    /// The name to show.
    pub name: String,
    /// Where the person's own file is, if it has one.
    #[prop(nullable)]
    pub path: Option<String>,
    /// The size in bytes of the person's own file, or of the copy.
    #[prop(nullable)]
    pub size: Option<f64>,
    /// Where the copy is, as a file address, if the host keeps one.
    #[prop(nullable)]
    pub copy: Option<String>,
}

/// What an attachment is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum AttachmentKind {
    /// A picture, which an agent can see.
    Picture,
    /// Any other file.
    File,
    /// A folder.
    Folder,
}

impl Attachment {
    /// What the screen shows of `attachment`. `copy` is the path of its copy, if the host has one.
    pub fn new(attachment: &protocol::Attachment, copy: Option<String>) -> Self {
        Self {
            id: attachment.id.clone(),
            kind: attachment.kind.into(),
            name: attachment.name.clone(),
            path: attachment.path.clone(),
            size: attachment.size.map(|bytes| bytes as f64),
            copy: copy.as_deref().map(file_address),
        }
    }
}

impl From<protocol::AttachmentKind> for AttachmentKind {
    fn from(kind: protocol::AttachmentKind) -> Self {
        match kind {
            protocol::AttachmentKind::Picture => Self::Picture,
            protocol::AttachmentKind::File => Self::File,
            protocol::AttachmentKind::Folder => Self::Folder,
        }
    }
}

/// The address of a file, as the screen reads it. Every byte that is not a letter, a digit or one of
/// `-._~/` is written in percent, so that a name with spaces or accents still reaches the screen.
pub fn file_address(path: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut address = "file://".to_owned();
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            address.push(char::from(byte));
        } else {
            address.push('%');
            address.push(char::from(HEX[usize::from(byte >> 4)]));
            address.push(char::from(HEX[usize::from(byte & 0x0F)]));
        }
    }
    address
}

#[cfg(test)]
mod tests {
    use evomix_protocol::{self as protocol, AttachmentCopy, AttachmentKind as Kind};

    use super::*;

    fn picture() -> protocol::Attachment {
        protocol::Attachment {
            id: "7c9e".to_owned(),
            kind: Kind::Picture,
            name: "login.png".to_owned(),
            path: Some("/Users/ada/Desktop/login.png".to_owned()),
            size: Some(1_480_233),
            modified: Some(1_798_624_801_123_456_789),
            copy: Some(AttachmentCopy {
                file: "login.png".to_owned(),
                converted: false,
            }),
        }
    }

    #[test]
    fn a_picture_shows_its_path_size_and_copy() {
        let shown = Attachment::new(
            &picture(),
            Some("/data/attachments/7c9e/login.png".to_owned()),
        );
        assert_eq!(
            shown,
            Attachment {
                id: "7c9e".to_owned(),
                kind: AttachmentKind::Picture,
                name: "login.png".to_owned(),
                path: Some("/Users/ada/Desktop/login.png".to_owned()),
                size: Some(1_480_233.0),
                copy: Some("file:///data/attachments/7c9e/login.png".to_owned()),
            }
        );
    }

    #[test]
    fn a_folder_without_a_copy_has_no_size_and_no_address() {
        let mut folder = picture();
        folder.kind = Kind::Folder;
        folder.size = None;
        folder.copy = None;
        let shown = Attachment::new(&folder, None);
        assert_eq!(
            (shown.kind, shown.size, shown.copy),
            (AttachmentKind::Folder, None, None)
        );
    }

    #[test]
    fn a_file_address_writes_what_is_not_plain_in_percent() {
        assert_eq!(
            file_address("/Users/ada/Documents/Ünïcode & spaces/a b.png"),
            "file:///Users/ada/Documents/%C3%9Cn%C3%AFcode%20%26%20spaces/a%20b.png"
        );
    }
}
