//! Cutting the bytes that a transcript gains into lines.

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
