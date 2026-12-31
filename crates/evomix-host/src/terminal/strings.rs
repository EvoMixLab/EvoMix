//! Sequences that carry text (`ESC ]`, `ESC P`, `ESC X`, `ESC ^` and `ESC _`). Only a few of them
//! pass to the emulator, and only as a whole.

/// The longest command that is held back until its end.
const HELD_LIMIT: usize = 8192;
/// The longest title that passes. The emulator can save 4,096 titles, so a longer one could fill
/// memory.
const TITLE_LIMIT: usize = 1024;
/// The longest link address that passes, in characters.
const LINK_LIMIT: usize = 2048;
/// The longest list of parameters of a link that passes. Every cell can have a link of its own.
const LINK_PARAMETERS_LIMIT: usize = 256;

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;

#[derive(Debug, Default)]
pub(super) struct Strings {
    state: State,
}

/// The states of the emulator's own parser, as far as they matter for strings. If the two
/// disagreed, a program could hide a string from this one. An `ESC` always goes on to the emulator,
/// because it also ends what came before it. If a string is dropped, `ESC \` is left of it, which
/// has no effect.
#[derive(Debug, Default)]
enum State {
    #[default]
    Ground,
    Escape,
    /// What has come after `ESC ]`. The emulator still waits behind the `ESC`.
    Command(Vec<u8>),
    Dropped {
        bell_ends: bool,
    },
}

impl Strings {
    /// The bytes that may go on to the emulator. A command that is not finished is held back until
    /// it is.
    pub(super) fn read(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(bytes.len());
        for &byte in bytes {
            self.state = match std::mem::take(&mut self.state) {
                State::Ground => in_ground(byte, &mut out),
                State::Escape => after_escape(byte, &mut out),
                State::Command(held) => in_command(held, byte, &mut out),
                State::Dropped { bell_ends } => in_dropped(bell_ends, byte, &mut out),
            };
        }
        out
    }
}

fn in_ground(byte: u8, out: &mut Vec<u8>) -> State {
    out.push(byte);
    if byte == ESC {
        State::Escape
    } else {
        State::Ground
    }
}

fn after_escape(byte: u8, out: &mut Vec<u8>) -> State {
    match byte {
        b']' => State::Command(Vec::new()),
        b'P' | b'X' | b'^' | b'_' => {
            out.push(b'\\');
            State::Dropped { bell_ends: false }
        }
        CAN | SUB | 0x20..=0x7e => {
            out.push(byte);
            State::Ground
        }
        // The emulator acts on control characters and skips what is not ASCII. The sequence goes on
        // after both.
        _ => {
            out.push(byte);
            State::Escape
        }
    }
}

fn in_command(mut held: Vec<u8>, byte: u8, out: &mut Vec<u8>) -> State {
    match byte {
        BEL | ESC => {
            if let Some(command) = allowed(&held) {
                out.push(b']');
                out.extend_from_slice(command);
                return in_ground(byte, out);
            }
            out.push(b'\\');
            in_dropped(true, byte, out)
        }
        CAN | SUB => in_ground(byte, out),
        // The emulator skips these, too.
        0x00..=0x1f => State::Command(held),
        _ if held.len() == HELD_LIMIT => {
            out.push(b'\\');
            State::Dropped { bell_ends: true }
        }
        _ => {
            held.push(byte);
            State::Command(held)
        }
    }
}

fn in_dropped(bell_ends: bool, byte: u8, out: &mut Vec<u8>) -> State {
    match byte {
        ESC => in_ground(byte, out),
        CAN | SUB => State::Ground,
        BEL if bell_ends => State::Ground,
        _ => State::Dropped { bell_ends },
    }
}

/// What passes of a finished command.
fn allowed(command: &[u8]) -> Option<&[u8]> {
    let (number, rest) = split(command);
    match (number, rest?) {
        (b"0" | b"2", title) if title.len() <= TITLE_LIMIT => Some(command),
        (b"8", link) => {
            // Without an address it ends the link before it.
            let (parameters, address) = split(link);
            let address = String::from_utf8_lossy(address?);
            let fits =
                parameters.len() <= LINK_PARAMETERS_LIMIT && address.chars().count() <= LINK_LIMIT;
            Some(if fits { command } else { b"8;;" })
        }
        (b"10" | b"11" | b"12", b"?") | (b"7501", _) => Some(command),
        _ => None,
    }
}

/// The part before the first semicolon, and the part after it.
fn split(text: &[u8]) -> (&[u8], Option<&[u8]>) {
    match text.iter().position(|&byte| byte == b';') {
        Some(at) => (&text[..at], Some(&text[at + 1..])),
        None => (text, None),
    }
}

#[cfg(test)]
mod tests;
