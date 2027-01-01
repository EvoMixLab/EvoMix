use evomix_protocol::{self as protocol, AttachmentCopy, AttachmentKind as Kind, MessageId};

use super::*;

#[test]
fn a_message_row_carries_its_attachments_with_their_copies() {
    let picture = protocol::Attachment {
        id: "7c9e".to_owned(),
        kind: Kind::Picture,
        name: "login.png".to_owned(),
        path: Some("/Users/ada/Desktop/login.png".to_owned()),
        size: Some(1_480_233),
        modified: None,
        copy: Some(AttachmentCopy {
            file: "login.png".to_owned(),
            converted: false,
        }),
    };
    let row = protocol::Row {
        number: 2,
        content: protocol::Content::Message {
            id: MessageId("m2".to_owned()),
            text: "What is wrong here?".to_owned(),
            attachments: vec![picture],
            mark: None,
        },
    };
    let copy_of = |_: &protocol::Attachment| Some("/data/attachments/7c9e/login.png".to_owned());
    let shown = Row::from_protocol(row, &copy_of);
    assert_eq!(shown.attachments.len(), 1);
    assert_eq!(shown.attachments[0].name, "login.png");
    assert_eq!(
        shown.attachments[0].copy.as_deref(),
        Some("file:///data/attachments/7c9e/login.png")
    );
}
