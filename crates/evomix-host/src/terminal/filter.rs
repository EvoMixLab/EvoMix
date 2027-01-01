//! What a program may do with its output. A parser reads it and writes anew what may pass. So the
//! emulator gets only whole sequences, and nothing that this parser has not understood.

use alacritty_terminal::vte::{Params, Parser, Perform};
use unicode_width::UnicodeWidthChar;

use super::{BlockedBy, ReportedState};
use commands::{Shortener, allowed, is_whole};

pub(super) mod answers;
mod commands;

/// The answer to the question whether somebody understands reports (OSC 7501).
const REPORTS_ANSWER: &[u8] =
    b"\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\";
/// How many characters without a width one letter keeps. The emulator has no limit.
const MARKS_PER_LETTER: usize = 16;
/// How often a letter may be repeated at once, or a step back to a tab stop. The emulator would do
/// it up to 65,535 times, which takes milliseconds for eight bytes. Programs use both within a row.
const REPEATS: u16 = 1000;

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;

#[derive(Default)]
pub(super) struct Filter {
    shortener: Shortener,
    parser: Parser,
    writer: Writer,
}

/// What the filter makes of one read.
#[derive(Default)]
pub(super) struct Passed {
    /// For the emulator.
    pub output: Vec<u8>,
    /// For the program, before anything that the emulator answers.
    pub answers: Vec<u8>,
    pub reports: Vec<ReportedState>,
    /// The program wants to know whether somebody understands its reports.
    pub was_asked: bool,
    /// A marked screen (mode 2026) has ended in this output.
    pub finished_one: bool,
}

impl Filter {
    pub(super) fn read(&mut self, bytes: &[u8]) -> Passed {
        let bytes = self.shortener.read(bytes);
        // If the last read has cut a letter, the parser can lose what stands behind it. So it gets
        // the rest of that letter alone.
        let rest = bytes.iter().take_while(|&&byte| byte & 0xc0 == 0x80);
        let (rest, others) = bytes.split_at(rest.count());
        self.parser.advance(&mut self.writer, rest);
        self.parser.advance(&mut self.writer, others);
        std::mem::take(&mut self.writer.passed)
    }
}

#[derive(Default)]
struct Writer {
    passed: Passed,
    /// From the first such report on, only people and the host's messages may write to the program.
    was_idle: bool,
    /// The marks on the last letter. Once the cursor has moved, there is no room for more, because
    /// they would go to another cell.
    marks: usize,
    /// The last character that has passed is a letter.
    repeatable: bool,
    /// The program has turned the wrapping of lines off.
    cuts_lines: bool,
}

impl Perform for Writer {
    fn print(&mut self, letter: char) {
        // The emulator takes the width from the same crate, and leaves out what has none.
        let Some(width) = letter.width() else {
            return;
        };
        match width {
            0 if self.marks >= MARKS_PER_LETTER => return,
            0 => self.marks += 1,
            // The emulator does not write a wide letter that does not fit, so its marks would go to
            // the one before it.
            2.. if self.cuts_lines => self.marks = MARKS_PER_LETTER,
            _ => self.marks = 0,
        }
        self.repeatable = width > 0;
        let mut bytes = [0; 4];
        let bytes = letter.encode_utf8(&mut bytes).as_bytes();
        self.passed.output.extend_from_slice(bytes);
    }

    fn execute(&mut self, byte: u8) {
        self.marks = MARKS_PER_LETTER;
        if byte.is_ascii() {
            self.passed.output.push(byte);
        }
    }

    fn csi_dispatch(&mut self, params: &Params, between: &[u8], ignore: bool, action: char) {
        let numbers = || params.iter().filter_map(|param| param.first().copied());
        match (between, action) {
            _ if ignore => return,
            (b">", 'q') if numbers().all(|number| number == 0) => {
                let name = concat!("\x1bP>|EvoMix ", env!("CARGO_PKG_VERSION"), "\x1b\\");
                self.passed.answers.extend_from_slice(name.as_bytes());
                return;
            }
            (b"", 'b' | 'Z') => {
                if action == 'Z' || self.repeatable {
                    let times = numbers().next().unwrap_or(1).clamp(1, REPEATS);
                    self.write_control([[times].as_slice()], between, action);
                }
                self.marks = MARKS_PER_LETTER;
                return;
            }
            // The emulator takes only exactly this for the end.
            (b"?", 'l') if params.iter().eq([[2026].as_slice()]) => {
                self.passed.finished_one = true;
            }
            (b"?", 'h' | 'l') if numbers().any(|number| number == 7) => {
                self.cuts_lines = action == 'l';
            }
            _ => {}
        }
        // Colors and clearing the row leave the cursor where it is.
        if !matches!(action, 'm' | 'K') {
            self.marks = MARKS_PER_LETTER;
        }
        self.write_control(params, between, action);
    }

    fn esc_dispatch(&mut self, between: &[u8], ignore: bool, byte: u8) {
        // `ESC \` ends a string, which has been dealt with already.
        if ignore || byte == b'\\' {
            return;
        }
        if (between, byte) == (b"", b'c') {
            self.cuts_lines = false;
        }
        self.marks = MARKS_PER_LETTER;
        self.passed.output.push(ESC);
        self.passed.output.extend_from_slice(between);
        self.passed.output.push(byte);
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], bell_terminated: bool) {
        if let [b"7501", body, ..] = params {
            if is_whole(params) {
                self.report(body);
            }
            return;
        }
        if let Some(command) = allowed(params) {
            let output = &mut self.passed.output;
            output.extend_from_slice(b"\x1b]");
            output.extend(command);
            output.extend_from_slice(if bell_terminated { b"\x07" } else { b"\x1b\\" });
        }
    }
}

impl Writer {
    /// Writes `ESC [`, the numbers and the action.
    fn write_control<'numbers>(
        &mut self,
        params: impl IntoIterator<Item = &'numbers [u16]>,
        between: &[u8],
        action: char,
    ) {
        let output = &mut self.passed.output;
        output.extend_from_slice(b"\x1b[");
        // Characters such as `?` stand in front of the numbers, and those such as `$` behind them.
        let (before, behind): (Vec<u8>, Vec<u8>) = between.iter().partition(|&&byte| byte >= b'<');
        output.extend(before);
        for (index, param) in params.into_iter().enumerate() {
            if index > 0 {
                output.push(b';');
            }
            for (index, &number) in param.iter().enumerate() {
                if index > 0 {
                    output.push(b':');
                }
                write_number(output, number);
            }
        }
        output.extend(behind);
        output.push(action as u8);
    }

    /// A report is a list such as `state=blocked:kind=question`, in any order.
    fn report(&mut self, body: &[u8]) {
        if body == b"?" {
            self.passed.was_asked = true;
            if !self.was_idle {
                self.passed.answers.extend_from_slice(REPORTS_ANSWER);
            }
            return;
        }
        let pairs: Vec<&[u8]> = body.split(|&byte| byte == b':').collect();
        let find = |key: &[u8]| pairs.iter().find_map(|pair| pair.strip_prefix(key));
        let reported = match find(b"state=") {
            Some(b"idle") => ReportedState::Idle,
            Some(b"working") => ReportedState::Working,
            Some(b"done") => ReportedState::Done,
            Some(b"error") => ReportedState::Error,
            Some(b"blocked") => ReportedState::Blocked(find(b"kind=").and_then(blocked_by)),
            _ => return,
        };
        self.was_idle |= reported == ReportedState::Idle;
        self.passed.reports.push(reported);
    }
}

fn write_number(output: &mut Vec<u8>, number: u16) {
    if number >= 10 {
        write_number(output, number / 10);
    }
    output.push(b'0' + (number % 10) as u8);
}

fn blocked_by(kind: &[u8]) -> Option<BlockedBy> {
    match kind {
        b"permission" => Some(BlockedBy::Permission),
        b"question" => Some(BlockedBy::Question),
        b"auth" => Some(BlockedBy::SignIn),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
