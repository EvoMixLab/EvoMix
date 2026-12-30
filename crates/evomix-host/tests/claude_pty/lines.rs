//! Cutting the bytes that a transcript gains into lines.

use std::io::{Read, Seek, SeekFrom, Write};

use crate::claude_pty::lines::LineBuffer;

fn text(lines: Vec<Vec<u8>>) -> Vec<String> {
    lines
        .into_iter()
        .map(|line| String::from_utf8_lossy(&line).into_owned())
        .collect()
}

#[test]
fn complete_lines_come_out_without_their_newline() {
    let mut buffer = LineBuffer::default();

    assert_eq!(text(buffer.push(b"one\ntwo\n")), ["one", "two"]);
    assert_eq!(buffer.offset(), 8);
}

#[test]
fn a_line_that_is_still_growing_waits_for_the_rest() {
    let mut buffer = LineBuffer::default();

    assert!(buffer.push(br#"{"a":"#).is_empty());
    assert_eq!(text(buffer.push(b"1}\n{\"b\":")), [r#"{"a":1}"#]);
    assert_eq!(text(buffer.push(b"2}\n")), [r#"{"b":2}"#]);
    assert_eq!(buffer.offset(), 16);
}

#[test]
fn a_character_split_between_two_reads_stays_whole() {
    let mut buffer = LineBuffer::default();
    let line = "\"é\"\n".as_bytes();
    let (head, tail) = line.split_at(2);

    assert!(buffer.push(head).is_empty());
    assert_eq!(buffer.push(tail), ["\"é\"".as_bytes().to_vec()]);
}

#[test]
fn empty_lines_are_lines() {
    let mut buffer = LineBuffer::default();

    assert_eq!(buffer.push(b"\n\n"), [Vec::<u8>::new(), Vec::new()]);
}

#[test]
fn the_offset_counts_every_byte_given() {
    let mut buffer = LineBuffer::default();

    buffer.push(b"abc");
    buffer.push(b"def\n");
    buffer.push(b"g");

    assert_eq!(buffer.offset(), 8);
}

#[test]
fn a_resumed_transcript_gives_out_only_the_lines_written_after_it() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("session.jsonl");
    std::fs::write(&path, "{\"old\":1}\n{\"old\":2}\n{\"old\":3}\n")?;

    // A resumed session appends to the same transcript: the cursor starts at its end.
    let mut buffer = LineBuffer::starting_at(std::fs::metadata(&path)?.len());
    let mut file = std::fs::OpenOptions::new().append(true).open(&path)?;
    file.write_all(b"{\"new\":1}\n{\"new\":2}\n")?;

    let mut reader = std::fs::File::open(&path)?;
    reader.seek(SeekFrom::Start(buffer.offset()))?;
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes)?;
    let lines = text(buffer.push(&bytes));

    assert_eq!(lines, [r#"{"new":1}"#, r#"{"new":2}"#]);
    Ok(())
}

#[test]
fn a_transcript_that_does_not_exist_yet_is_read_from_the_start() {
    let mut buffer = LineBuffer::starting_at(0);

    assert_eq!(buffer.offset(), 0);
    assert_eq!(text(buffer.push(b"{\"first\":1}\n")), [r#"{"first":1}"#]);
}

#[test]
fn the_complete_offset_leaves_out_a_line_that_has_not_ended() {
    let mut buffer = LineBuffer::starting_at(10);

    assert_eq!(buffer.complete_offset(), 10);
    buffer.push(b"one\ntw");
    assert_eq!(buffer.offset(), 16);
    assert_eq!(buffer.complete_offset(), 14);
    buffer.push(b"o\n");
    assert_eq!(buffer.complete_offset(), 18);
}
