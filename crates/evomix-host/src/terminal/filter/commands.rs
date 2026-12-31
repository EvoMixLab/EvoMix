//! Commands, which are the sequences that start with `ESC ]`.

use super::{BEL, CAN, ESC, SUB};

/// How much of a command the parser gets.
const COMMAND_LIMIT: usize = 8192;
/// How many parts of a command the parser keeps. It drops what stands behind them.
const PARTS_LIMIT: usize = 16;
/// The longest title that passes. The emulator can save 4,096 titles, so a longer one could fill
/// memory.
const TITLE_LIMIT: usize = 1024;
/// The longest link address that passes, in characters.
const LINK_LIMIT: usize = 2048;
/// The longest list of parameters of a link that passes. Every cell can have a link of its own.
const LINK_PARAMETERS_LIMIT: usize = 256;

/// Cuts commands that are too long, because the parser keeps one in memory until it ends.
#[derive(Debug, Default)]
pub(super) struct Shortener {
    place: Place,
}

/// Where the parser stands, as far as commands go.
#[derive(Debug, Clone, Copy, Default)]
enum Place {
    #[default]
    Outside,
    Escape,
    /// In a command, of which the parser has got so many bytes.
    Command(usize),
}

impl Shortener {
    pub(super) fn read(&mut self, bytes: &[u8]) -> Vec<u8> {
        let kept = bytes.iter().copied().filter(|&byte| self.keeps(byte));
        kept.collect()
    }

    fn keeps(&mut self, byte: u8) -> bool {
        self.place = match (self.place, byte) {
            (_, ESC) => Place::Escape,
            (_, CAN | SUB) => Place::Outside,
            (Place::Escape, b']') => Place::Command(0),
            // The parser acts on control characters and skips what is not ASCII. The sequence goes
            // on after both.
            (Place::Escape, ..=0x1f | 0x7f..) => Place::Escape,
            (Place::Command(_), BEL) => Place::Outside,
            // The parser leaves these out. If they counted, a command that was cut could look whole.
            (Place::Command(_), ..=0x1f) => return false,
            (Place::Command(COMMAND_LIMIT), _) => return false,
            (Place::Command(length), _) => Place::Command(length + 1),
            _ => Place::Outside,
        };
        true
    }
}

/// What passes of a command. It comes here as the parser gives it: in its parts between semicolons,
/// without the `ESC ]` and its end.
pub(super) fn allowed(parts: &[&[u8]]) -> Option<Vec<u8>> {
    let command = parts.join(&b';');
    let is_whole = is_whole(parts);
    let (number, rest) = split(&command);
    let passes = match (number, rest?) {
        (b"0" | b"2", title) => is_whole && title.len() <= TITLE_LIMIT,
        (b"8", link) => {
            let (parameters, address) = split(link);
            let characters = String::from_utf8_lossy(address.unwrap_or_default())
                .chars()
                .count();
            let fits = parameters.len() <= LINK_PARAMETERS_LIMIT && characters <= LINK_LIMIT;
            if !is_whole || !fits {
                // Without this, the link before it would go on.
                return Some(b"8;;".to_vec());
            }
            address.is_some()
        }
        (b"10" | b"11" | b"12", question) => question == b"?",
        _ => false,
    };
    passes.then_some(command)
}

/// Whether the parser has kept all of a command. A part of an address would be another address.
pub(super) fn is_whole(parts: &[&[u8]]) -> bool {
    parts.len() < PARTS_LIMIT && parts.join(&b';').len() < COMMAND_LIMIT
}

/// The part before the first semicolon, and the part after it.
fn split(text: &[u8]) -> (&[u8], Option<&[u8]>) {
    match text.iter().position(|&byte| byte == b';') {
        Some(at) => (&text[..at], Some(&text[at + 1..])),
        None => (text, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_without_an_end_is_cut() {
        let mut shortener = Shortener::default();
        let piece = [b'x'; 4096];
        for before in [
            b"\x1b]0;".as_slice(),
            b"\x1b]0;a\x07\x1b\0\xff]",
            b"\x1b[1\x1b]",
        ] {
            shortener.read(before);
            let kept: usize = (0..5000).map(|_| shortener.read(&piece).len()).sum();
            assert!((8190..=8192).contains(&kept));
            assert!(shortener.read(b"x\x07ok") == b"\x07ok");
        }
        // Everything else has no limit.
        for before in [
            b"\x1b]0;a\x18".as_slice(),
            b"\x1b(]",
            b"\x1b[]",
            b"\x1bP]",
            b"]",
        ] {
            shortener.read(before);
            let kept: usize = (0..50).map(|_| shortener.read(&piece).len()).sum();
            assert!(kept == 50 * piece.len());
        }
    }
}
