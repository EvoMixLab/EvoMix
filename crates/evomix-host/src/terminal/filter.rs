//! What a program may do with its output. The filter reads it before the emulator does, and answers
//! what the emulator would leave open.

use alacritty_terminal::vte::{Params, Parser, Perform};

use super::strings::Strings;
use super::{BlockedBy, ReportedState};

/// The answer to the question whether somebody understands reports (OSC 7501).
const REPORTS_ANSWER: &[u8] =
    b"\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\";

/// The answers of the emulator that may pass. A `#` stands for one or more digits.
const ANSWER_SHAPES: [&str; 6] = [
    "\x1b[?6c",
    "\x1b[>0;#;1c",
    "\x1b[0n",
    "\x1b[#;#R",
    "\x1b[8;#;#t",
    "\x1b[?#;#$y",
];

#[derive(Default)]
pub(super) struct Filter {
    strings: Strings,
    parser: Parser,
    sink: Sink,
}

/// What the filter passes on from one read.
pub(super) struct Passed {
    /// For the emulator.
    pub output: Vec<u8>,
    /// For the program, before anything that the emulator answers.
    pub answers: Vec<u8>,
    pub reports: Vec<ReportedState>,
    /// A marked screen (mode 2026) has ended in this output.
    pub finished_one: bool,
}

impl Filter {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn read(&mut self, bytes: &[u8]) -> Passed {
        let output = self.strings.read(bytes);
        self.parser.advance(&mut self.sink, &output);
        Passed {
            output,
            answers: std::mem::take(&mut self.sink.answers),
            reports: std::mem::take(&mut self.sink.reports),
            finished_one: std::mem::take(&mut self.sink.finished_one),
        }
    }
}

/// Whether an answer of the emulator may go to the program. An answer arrives as if somebody had
/// typed it, so it must never carry text that the program has chosen.
pub(super) fn may_pass(answer: &str) -> bool {
    ANSWER_SHAPES
        .iter()
        .any(|shape| matches_shape(answer.as_bytes(), shape.as_bytes()))
}

fn matches_shape(mut text: &[u8], mut shape: &[u8]) -> bool {
    while let Some((&first, rest)) = shape.split_first() {
        if first == b'#' {
            let digits = text.iter().take_while(|byte| byte.is_ascii_digit()).count();
            if digits == 0 {
                return false;
            }
            text = &text[digits..];
        } else {
            let Some((&next, after)) = text.split_first() else {
                return false;
            };
            if next != first {
                return false;
            }
            text = after;
        }
        shape = rest;
    }
    text.is_empty()
}

/// Collects what the parser finds.
#[derive(Default)]
struct Sink {
    answers: Vec<u8>,
    reports: Vec<ReportedState>,
    finished_one: bool,
    /// From the first such report on, only people and the host's messages may write to the program.
    was_idle: bool,
}

impl Perform for Sink {
    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], ignore: bool, action: char) {
        if ignore {
            return;
        }
        match (intermediates, action) {
            (b">", 'q')
                if params
                    .iter()
                    .all(|param| param.first().is_none_or(|&value| value == 0)) =>
            {
                let name = concat!("\x1bP>|EvoMix ", env!("CARGO_PKG_VERSION"), "\x1b\\");
                self.answers.extend_from_slice(name.as_bytes());
            }
            (b"?", 'l')
                if params
                    .iter()
                    .map(|param| param.first().copied())
                    .eq([Some(2026)]) =>
            {
                self.finished_one = true;
            }
            _ => {}
        }
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], _bell_terminated: bool) {
        if params.first().copied() != Some(b"7501".as_slice()) {
            return;
        }
        match params.get(1).copied() {
            Some(b"?") => {
                if !self.was_idle {
                    self.answers.extend_from_slice(REPORTS_ANSWER);
                }
            }
            Some(body) => self.report(body),
            None => {}
        }
    }
}

impl Sink {
    /// A report is a list such as `state=blocked:kind=question`, in any order.
    fn report(&mut self, body: &[u8]) {
        let pairs: Vec<&[u8]> = body.split(|&byte| byte == b':').collect();
        let find = |key: &[u8]| pairs.iter().find_map(|pair| pair.strip_prefix(key));
        let Some(state) = find(b"state=") else {
            return;
        };
        let reported = match state {
            b"idle" => ReportedState::Idle,
            b"working" => ReportedState::Working,
            b"done" => ReportedState::Done,
            b"error" => ReportedState::Error,
            b"blocked" => ReportedState::Blocked(find(b"kind=").and_then(blocked_by)),
            _ => return,
        };
        self.was_idle |= reported == ReportedState::Idle;
        self.reports.push(reported);
    }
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
