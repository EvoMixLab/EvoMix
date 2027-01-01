use serde::{Deserialize, Serialize};

/// Something that a person has added to a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    /// Also the name of the folder with its copy.
    pub id: String,
    pub kind: AttachmentKind,
    /// For people to read.
    pub name: String,
    /// Where the person's own file is, after symbolic links. Empty for what has no file of its own,
    /// and for a path that is not valid UTF-8 or has a control character.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Of the person's own file, or of the data. Empty for a folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// When the person's own file was last changed, in nanoseconds since 1970.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modified: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copy: Option<AttachmentCopy>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentKind {
    Picture,
    File,
    Folder,
}

/// What EvoMix keeps of an attachment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentCopy {
    /// The name of the file.
    pub file: String,
    /// No agent takes the original as a picture, so the copy has another format.
    pub converted: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Messages in databases have these forms, so a change here makes them unreadable.
    #[test]
    fn an_attachment_keeps_its_stored_form() -> Result<(), serde_json::Error> {
        let owned = str::to_owned;
        let picture = Attachment {
            id: owned("7c9e"),
            kind: AttachmentKind::Picture,
            name: owned("login.png"),
            path: Some(owned("/work/login.png")),
            size: Some(1_480_233),
            modified: Some(1_798_624_801_123_456_789),
            copy: Some(AttachmentCopy {
                file: owned("login.png"),
                converted: false,
            }),
        };
        let folder = Attachment {
            id: owned("7c9f"),
            kind: AttachmentKind::Folder,
            name: owned("design"),
            path: Some(owned("/work/design")),
            size: None,
            modified: None,
            copy: None,
        };
        let data = Attachment {
            id: owned("7ca0"),
            kind: AttachmentKind::File,
            name: owned("invoice.pdf"),
            path: None,
            size: Some(12),
            modified: None,
            copy: Some(AttachmentCopy {
                file: owned("invoice.pdf"),
                converted: false,
            }),
        };
        for (attachment, form) in [
            (
                picture,
                r#"{"id":"7c9e","kind":"picture","name":"login.png","path":"/work/login.png","size":1480233,"modified":1798624801123456789,"copy":{"file":"login.png","converted":false}}"#,
            ),
            (
                folder,
                r#"{"id":"7c9f","kind":"folder","name":"design","path":"/work/design"}"#,
            ),
            (
                data,
                r#"{"id":"7ca0","kind":"file","name":"invoice.pdf","size":12,"copy":{"file":"invoice.pdf","converted":false}}"#,
            ),
        ] {
            assert_eq!(serde_json::to_string(&attachment)?, form);
            assert_eq!(serde_json::from_str::<Attachment>(form)?, attachment);
        }
        Ok(())
    }
}
