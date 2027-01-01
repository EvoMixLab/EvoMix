//! Made-up output of a program, from a fixed seed, for the tests of the screen. It writes only what
//! a program can write: text, lines, moves of the cursor, scrolling, the second screen and marked
//! screens.

use fastrand::Rng;

use super::Screen;

/// A screen after this output, for the tests of other modules.
pub(crate) fn screen_with(columns: u16, rows: u16, output: &[u8]) -> Screen {
    let mut screen = Screen::new(columns, rows, 1000);
    read(&mut screen, output);
    screen
}

pub(crate) fn read(screen: &mut Screen, output: &[u8]) {
    assert!(screen.read(output).is_ok(), "the emulator has crashed");
}

/// Some output of a program. `clears` adds the codes that delete the history and reset the
/// terminal.
pub(super) fn piece(rng: &mut Rng, number: &mut u64, clears: bool, big: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let steps = if big { 60 } else { 12 };
    for _ in 0..1 + rng.u64(..steps) {
        *number += 1;
        let codes = if clears { 40 } else { 34 };
        let kind = rng.u64(..codes);
        out.extend(step(rng, *number, kind));
    }
    out
}

fn step(rng: &mut Rng, number: u64, kind: u64) -> Vec<u8> {
    let text = match kind {
        0..=15 => format!("line {number}\r\n"),
        16..=18 => {
            let words = "long ".repeat(rng.usize(..60));
            format!("{number} {words}\r\n")
        }
        19 => "\x1b[2J".to_owned(),
        20 => format!("\x1b[{}S", 1 + rng.u64(..30)),
        21 => format!("\x1b[{};{}r", 1 + rng.u64(..3), 5 + rng.u64(..6)),
        22 => "\x1b[r".to_owned(),
        23 => format!("\x1b[{};1H", 1 + rng.u64(..12)),
        24 => format!("\x1b[{}T", 1 + rng.u64(..5)),
        25 => format!("\x1b[{}L", 1 + rng.u64(..5)),
        26 => format!("\x1b[{}M", 1 + rng.u64(..5)),
        27 | 28 => "\x1b[?1049h".to_owned(),
        29..=31 => "\x1b[?1049l".to_owned(),
        32 => "\x1bM".to_owned(),
        33 => "\x1b[?2026h\r\n\r\nx\r\n\x1b[?2026l".to_owned(),
        34 | 35 => "\x1b[3J".to_owned(),
        36 => "\x1bc".to_owned(),
        _ => "\r\n".repeat(rng.usize(..1400) / 10),
    };
    text.into_bytes()
}

/// Bytes of any value, which may hold escape sequences or none.
pub(super) fn random_bytes(rng: &mut Rng, count: usize) -> Vec<u8> {
    (0..count).map(|_| rng.u8(..)).collect()
}

/// Escape codes with numbers up to 300, wide letters and line breaks.
pub(crate) fn escape_codes(rng: &mut Rng, count: usize) -> Vec<u8> {
    const FINAL: &[u8] = b"@ABCDEFGHIJKLMPSTXZ`abcdfghlmnqrstu";
    let mut out = Vec::with_capacity(count + 64);
    while out.len() < count {
        out.extend_from_slice(b"\x1b[");
        if rng.u8(..3) == 0 {
            out.push(b'?');
        }
        for index in 0..rng.usize(..4) {
            if index > 0 {
                out.push(b';');
            }
            out.extend_from_slice(rng.u32(..300).to_string().as_bytes());
        }
        out.push(FINAL[rng.usize(..FINAL.len())]);
        if rng.bool() {
            out.extend_from_slice("\u{4e16}x\n".as_bytes());
        }
    }
    out
}
