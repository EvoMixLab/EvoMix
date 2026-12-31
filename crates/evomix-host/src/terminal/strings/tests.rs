use alacritty_terminal::vte::{Params, Parser, Perform};
use fastrand::Rng;

use super::*;

fn passed(output: &[u8]) -> Vec<u8> {
    Strings::default().read(output)
}

/// What the emulator's own parser finds in some output, except for the ends of strings.
#[derive(Default, PartialEq)]
struct Found {
    effects: String,
    commands: Vec<Vec<u8>>,
}

impl Found {
    fn of(output: &[u8]) -> Self {
        let mut found = Self::default();
        Parser::new().advance(&mut found, output);
        found
    }
}

impl Perform for Found {
    fn print(&mut self, letter: char) {
        self.effects.push(letter);
    }

    fn execute(&mut self, byte: u8) {
        if ![CAN, SUB].contains(&byte) {
            self.effects += &format!("<{byte}>");
        }
    }

    fn csi_dispatch(&mut self, params: &Params, between: &[u8], ignore: bool, action: char) {
        self.effects += &format!("<{params:?} {between:?} {ignore} {action}>");
    }

    fn esc_dispatch(&mut self, between: &[u8], ignore: bool, byte: u8) {
        if byte != b'\\' {
            self.effects += &format!("<{between:?} {ignore} {byte}>");
        }
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], _bell_terminated: bool) {
        self.commands.push(params.join(&b';'));
    }
}

#[test]
fn what_passes_has_the_expected_effect() {
    let cases: [(&[u8], &[u8]); 20] = [
        (b"\x1b]0;a\x07ok", b"\x1b]0;a\x07ok"),
        (b"\x1b]2;a\x1b\\ok", b"\x1b]2;a\x07ok"),
        (b"\x1b]0;a\x1b[31mok", b"\x1b]0;a\x07\x1b[31mok"),
        (b"\x1b]0;a\x18ok", b"ok"),
        (b"\x1b]10;?\x07ok", b"\x1b]10;?\x07ok"),
        (b"\x1b]10;#ffffff\x07ok", b"ok"),
        (b"\x1b]52;c;aGk=\x07ok", b"ok"),
        (b"\x1b]7501;state=idle\x07ok", b"\x1b]7501;state=idle\x07ok"),
        (b"\x1b]\r0;a\nb\x07ok", b"\x1b]0;ab\x07ok"),
        // Only a command ends with a bell.
        (b"\x1bPqa\x07b\x1b\\ok", b"ok"),
        (b"\x1bXa\x07b\x18ok", b"ok"),
        (b"\x1b^a\x07b\x1a]ok", b"]ok"),
        (b"\x1b_Ga\x07b\x1b\\ok", b"ok"),
        // The escape of a string that is dropped ends what came before it.
        (b"\x1b]0;a\x1b]9;b\x07ok", b"\x1b]0;a\x07ok"),
        (b"\x1b]0;a\x1bPb\x1b\\ok", b"\x1b]0;a\x07ok"),
        (b"\x1b[1\x1b]9;b\x07mok", b"mok"),
        // What the emulator skips after an escape hides no string.
        (b"\x1b\0]9;b\x07ok", b"\0ok"),
        (b"\x1b\x07\r]9;b\x07ok", b"\x07\rok"),
        (b"\x1b\x7f\xff]9;b\x07ok", b"ok"),
        (b"\x1b\x1b]9;b\x07ok", b"ok"),
    ];
    for (output, expected) in cases {
        assert!(
            Found::of(&passed(output)) == Found::of(expected),
            "{}",
            output.escape_ascii()
        );
    }
}

#[test]
fn nothing_but_strings_is_changed() {
    let half = "t".repeat(700);
    let parts: [&[u8]; 20] = [
        b"\x1b",
        b"\x1b]0;",
        b"\x1b]9;",
        b"\x1b\\",
        b"\x07",
        b"\x18",
        b"\0",
        b"\x7f",
        b"\xff",
        b"]",
        b"0;",
        b"P",
        b"_",
        b"\\",
        b"[",
        b"(",
        b"m",
        "\u{4e16}".as_bytes(),
        b"\xc2\x9d",
        half.as_bytes(),
    ];
    let mut rng = Rng::with_seed(60);
    let mut titles = 0;
    for history in 0..20_000 {
        let pieces: Vec<&[u8]> = (0..12).map(|_| parts[rng.usize(..parts.len())]).collect();
        let mut strings = Strings::default();
        let passed: Vec<u8> = pieces
            .iter()
            .flat_map(|piece| strings.read(piece))
            .collect();
        let (mut before, after) = (Found::of(&pieces.concat()), Found::of(&passed));
        assert!(before.effects == after.effects, "history {history}");
        titles += after.commands.len();
        // A cancelled command counts for the emulator, but not for the filter.
        if !pieces.contains(&b"\x18".as_slice()) {
            let fits = |command: &Vec<u8>| command.starts_with(b"0;") && command.len() <= 1026;
            before.commands.retain(fits);
            assert!(before.commands == after.commands, "history {history}");
        }
    }
    assert!(titles > 1000, "only {titles} titles have passed");
}

#[test]
fn a_command_waits_for_its_end() {
    let mut strings = Strings::default();
    assert!(strings.read(b"a\x1b") == b"a\x1b");
    assert!(strings.read(b"]0;").is_empty());
    assert!(strings.read(b"b").is_empty());
    assert!(strings.read(b"\x07c") == b"]0;b\x07c");
}

#[test]
fn long_text_is_dropped() {
    let title = |count: usize| format!("\x1b]0;{}\x07", "a".repeat(count)).into_bytes();
    assert!(passed(&title(1024)) == title(1024));
    assert!(Found::of(&passed(&title(1025))).commands.is_empty());

    // Instead of a link that is too long, the link before it ends.
    let end = b"\x1b]8;;\x07";
    let link = |count: usize| format!("\x1b]8;;{}\x07", "\u{e9}".repeat(count)).into_bytes();
    assert!(passed(&link(2048)) == link(2048));
    assert!(passed(&link(2049)) == end);
    let with_id = |count: usize| format!("\x1b]8;{};a\x07", "i".repeat(count)).into_bytes();
    assert!(passed(&with_id(256)) == with_id(256));
    assert!(passed(&with_id(257)) == end);
}

#[test]
fn no_more_than_8_kib_are_held_back() {
    let mut strings = Strings::default();
    strings.read(b"\x1b]0;");
    let piece = vec![b'x'; 4096];
    for _ in 0..(20 << 20) / 4096 {
        strings.read(&piece);
        if let State::Command(held) = &strings.state {
            assert!(held.len() <= HELD_LIMIT);
        }
    }
    assert!(strings.read(b"\x07ok") == b"ok");
}
