//! Commands, which are the sequences that start with `ESC ]`.

use super::{BEL, CAN, ESC, SUB};

/// How much of a command the parser gets.
const COMMAND_LIMIT: usize = 8192;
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
            (Place::Command(COMMAND_LIMIT), _) => return false,
            (Place::Command(length), _) => Place::Command(length + 1),
            _ => Place::Outside,
        };
        true
    }
}

/// What passes of a command, which comes here without the `ESC ]` and its end.
pub(super) fn allowed(command: &[u8]) -> Option<&[u8]> {
    let (number, rest) = split(command);
    match (number, rest?) {
        (b"0" | b"2", title) if title.len() <= TITLE_LIMIT => Some(command),
        (b"8", link) => {
            let (parameters, address) = split(link);
            let address = String::from_utf8_lossy(address?);
            let fits =
                parameters.len() <= LINK_PARAMETERS_LIMIT && address.chars().count() <= LINK_LIMIT;
            // A link without an address ends the one before it.
            Some(if fits { command } else { b"8;;" })
        }
        (b"10" | b"11" | b"12", b"?") => Some(command),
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
            assert!((COMMAND_LIMIT - 2..=COMMAND_LIMIT).contains(&kept));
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
