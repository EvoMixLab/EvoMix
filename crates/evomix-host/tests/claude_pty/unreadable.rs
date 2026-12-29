//! Lines of a transcript that cannot be read as they are, and halves of characters repaired.

use crate::claude_pty::transcript::{Record, Transcript};

#[test]
fn a_line_that_cannot_be_read_is_an_error() {
    let mut transcript = Transcript::default();

    let Err(error) = transcript.take(b"{not json") else {
        panic!("not an error");
    };
    assert!(error.message.contains("not JSON"), "{}", error.message);

    let Err(error) = transcript.take(br#"{"type": "user", "message": {"content": "x"}}"#) else {
        panic!("not an error");
    };
    assert!(
        error.message.contains("cannot read a line"),
        "{}",
        error.message
    );
}

#[test]
fn a_character_cut_in_half_is_repaired_and_the_line_is_read() {
    let mut transcript = Transcript::default();
    // Claude Code cut an emoji in the middle; the half is a lone `\ud83d` escape in the JSON.
    let line =
        br#"{"type":"user","uuid":"u1","message":{"role":"user","content":"before \ud83d after"}}"#;

    assert_eq!(
        transcript.take(line),
        Ok(Some(Record::User {
            uuid: "u1".to_owned(),
            text: "before \u{fffd} after".to_owned(),
        }))
    );
}

#[test]
fn a_whole_emoji_written_as_two_escapes_stays_as_it_is() {
    let mut transcript = Transcript::default();
    let line =
        br#"{"type":"user","uuid":"u1","message":{"role":"user","content":"hi \ud83d\ude00"}}"#;

    assert_eq!(
        transcript.take(line),
        Ok(Some(Record::User {
            uuid: "u1".to_owned(),
            text: "hi \u{1f600}".to_owned(),
        }))
    );
}

#[test]
fn the_message_does_not_quote_the_line() {
    let mut transcript = Transcript::default();

    let Err(error) = transcript.take(br#"{"type": "user", "uuid": "u1", "content": "secret"}"#)
    else {
        panic!("not an error");
    };
    assert!(!error.message.contains("secret"), "{}", error.message);

    let Err(error) = transcript.take(b"{\"type\":\"user\",\"content\":\"secret") else {
        panic!("not an error");
    };
    assert!(!error.message.contains("secret"), "{}", error.message);

    // A value of the wrong type is echoed by the JSON reader; the message must not keep it.
    let wrong_type = br#"{"type": "user", "uuid": "u1", "isMeta": "SECRET-TEXT", "message": {"role": "user", "content": "hi"}}"#;
    let Err(error) = transcript.take(wrong_type) else {
        panic!("not an error");
    };
    assert!(!error.message.contains("SECRET"), "{}", error.message);
}

#[test]
fn a_lone_low_half_is_repaired_too() {
    let mut transcript = Transcript::default();
    let line =
        br#"{"type":"user","uuid":"u1","message":{"role":"user","content":"before \udc00 after"}}"#;

    assert_eq!(
        transcript.take(line),
        Ok(Some(Record::User {
            uuid: "u1".to_owned(),
            text: "before \u{fffd} after".to_owned(),
        }))
    );
}

#[test]
fn an_escaped_backslash_before_a_half_is_not_a_half() {
    let mut transcript = Transcript::default();
    // `\\ud83d` is a literal backslash and the letters ud83d; only the lone `\ud83d` is a half.
    let line =
        br#"{"type":"user","uuid":"u1","message":{"role":"user","content":"a \\ud83d b \ud83d"}}"#;

    assert_eq!(
        transcript.take(line),
        Ok(Some(Record::User {
            uuid: "u1".to_owned(),
            text: "a \\ud83d b \u{fffd}".to_owned(),
        }))
    );
}

#[test]
fn a_byte_that_is_not_utf8_is_repaired_and_the_line_is_read() {
    let mut transcript = Transcript::default();
    let line = b"{\"type\":\"user\",\"uuid\":\"u1\",\"message\":{\"role\":\"user\",\"content\":\"before \xff after\"}}";

    assert_eq!(
        transcript.take(line),
        Ok(Some(Record::User {
            uuid: "u1".to_owned(),
            text: "before \u{fffd} after".to_owned(),
        }))
    );
}
