//! What a person does in a terminal, as the bytes that the program reads, and the cleaning of
//! pasted text.

use evomix_protocol::terminal::{Button, Cell, Input, MouseAction};

use super::Screen;

/// The bit that xterm adds to the code of a move.
const MOTION: u8 = 32;
/// The button code of no button: a release in the old form, and a move without a button.
const NO_BUTTON: u8 = 3;
const PASTE_BEGINS: &str = "\x1b[200~";
const PASTE_ENDS: &str = "\x1b[201~";

/// What the program gets when a person does this. Empty: nothing.
pub(super) fn bytes(input: &Input, screen: &Screen, line_break: &str) -> Vec<u8> {
    match input {
        Input::Keys(text) => text.as_bytes().to_vec(),
        Input::LineBreak => line_break.as_bytes().to_vec(),
        // A terminal sends an empty paste for a picture, and the program looks at the clipboard.
        Input::Paste(text) if text.is_empty() && screen.wants().marked_paste => {
            [PASTE_BEGINS, PASTE_ENDS].concat().into_bytes()
        }
        Input::Paste(text) => paste(text, screen.wants().marked_paste),
        Input::Mouse {
            action,
            at,
            shift,
            option,
            control,
        } => {
            let modifiers = 4 * u8::from(*shift) + 8 * u8::from(*option) + 16 * u8::from(*control);
            mouse(*action, *at, modifiers, screen)
        }
    }
}

/// Clean text as a paste. Without marks, a line break is Return.
pub(crate) fn paste(text: &str, marked: bool) -> Vec<u8> {
    let cleaned = clean(text);
    if marked && !cleaned.is_empty() {
        [PASTE_BEGINS, &cleaned, PASTE_ENDS].concat().into_bytes()
    } else {
        cleaned.replace('\n', "\r").into_bytes()
    }
}

/// Text that cannot end a paste or press a key other than Return and Tab.
pub(crate) fn clean(text: &str) -> String {
    let mut cleaned = String::with_capacity(text.len());
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        match letter {
            '\r' => {
                letters.next_if_eq(&'\n');
                cleaned.push('\n');
            }
            '\n' | '\x0b' | '\x0c' | '\u{85}' => cleaned.push('\n'),
            '\t' => cleaned.push('\t'),
            _ if letter.is_control() || is_direction_mark(letter) => {}
            _ => cleaned.push(letter),
        }
    }
    cleaned
}

/// The marks that turn the direction of writing.
fn is_direction_mark(letter: char) -> bool {
    matches!(
        letter,
        '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

fn mouse(action: MouseAction, at: Cell, modifiers: u8, screen: &Screen) -> Vec<u8> {
    let modes = screen.mouse();
    let asked = asks_for_mouse(screen);
    match action {
        MouseAction::Press(button) if asked => {
            report(button_code(button), modifiers, false, at, screen)
        }
        MouseAction::Release(button) if asked => {
            report(button_code(button), modifiers, true, at, screen)
        }
        MouseAction::Move(Some(button)) if modes.drags || modes.moves => {
            report(MOTION + button_code(button), modifiers, false, at, screen)
        }
        MouseAction::Move(None) if modes.moves => {
            report(MOTION + NO_BUTTON, modifiers, false, at, screen)
        }
        MouseAction::Wheel { lines } => wheel(lines, at, modifiers, screen),
        _ => Vec::new(),
    }
}

/// One event for each row that the wheel moves, but not more than the screen has rows. A program
/// that uses the whole screen without the mouse gets arrow keys instead.
fn wheel(lines: i16, at: Cell, modifiers: u8, screen: &Screen) -> Vec<u8> {
    let count = usize::from(lines.unsigned_abs().min(screen.rows()));
    let up = lines < 0;
    if asks_for_mouse(screen) {
        let code = if up { 64 } else { 65 };
        report(code, modifiers, false, at, screen).repeat(count)
    } else if screen.mouse().wheel_is_arrows {
        arrow(up, screen.wants().application_arrows).repeat(count)
    } else {
        Vec::new()
    }
}

fn asks_for_mouse(screen: &Screen) -> bool {
    let modes = screen.mouse();
    modes.clicks || modes.drags || modes.moves
}

fn button_code(button: Button) -> u8 {
    match button {
        Button::Left => 0,
        Button::Middle => 1,
        Button::Right => 2,
    }
}

/// The arrow key of a wheel step. Its code depends on the mode that the program has set.
fn arrow(up: bool, application: bool) -> &'static [u8] {
    match (up, application) {
        (true, false) => b"\x1b[A",
        (false, false) => b"\x1b[B",
        (true, true) => b"\x1bOA",
        (false, true) => b"\x1bOB",
    }
}

/// One report of a mouse event, in the text form if the program asks for it. The old forms have
/// the code, the column and the row as one character each, 32 more than their value, and a
/// release has code 3. In the oldest one a character is a byte. A place above 223 has none, so
/// nothing is sent.
fn report(base: u8, modifiers: u8, release: bool, at: Cell, screen: &Screen) -> Vec<u8> {
    let modes = screen.mouse();
    let column = at.column.min(screen.columns().saturating_sub(1)) + 1;
    let row = at.row.min(screen.rows().saturating_sub(1)) + 1;
    if modes.as_text {
        let end = if release { 'm' } else { 'M' };
        let code = base + modifiers;
        return format!("\x1b[<{code};{column};{row}{end}").into_bytes();
    }
    let code = (if release { NO_BUTTON } else { base }) + modifiers;
    let character = |number: u16| {
        let number = u32::from(number) + 32;
        if modes.as_utf8 {
            char::from_u32(number).map(|letter| letter.to_string().into_bytes())
        } else {
            u8::try_from(number).ok().map(|byte| vec![byte])
        }
    };
    let numbers = [u16::from(code), column, row].map(character);
    match numbers.into_iter().collect::<Option<Vec<_>>>() {
        Some(numbers) => [b"\x1b[M".to_vec(), numbers.concat()].concat(),
        None => Vec::new(),
    }
}

/// What `clean` has to do: each text, and what is left of it. The driver of Claude Code has such a
/// function of its own for now, and its tests use the same table.
#[cfg(test)]
pub(crate) const CLEANED: &[(&str, &str)] = &[
    (
        "a\r\nb\rc\u{85}d\te\x00f\x07g\x1b[201~h\x7fi\u{9b}j",
        "a\nb\nc\nd\tefg[201~hij",
    ),
    ("a\x0bb\x0cc", "a\nb\nc"),
    ("a\u{80}b\u{90}c\u{9d}d\u{9f}e", "abcde"),
    ("x\x1b[201~y\x1b[200~z", "x[201~y[200~z"),
    (
        "\u{61c}a\u{200e}b\u{200f}c\u{2066}d\u{2067}e\u{2068}f\u{2069}g",
        "abcdefg",
    ),
    ("\u{202a}a\u{202b}b\u{202c}c\u{202d}d\u{202e}e", "abcde"),
    (
        "\u{200b}a\u{feff}b\u{e0041}c\u{200d}\u{200c}d",
        "\u{200b}a\u{feff}b\u{e0041}c\u{200d}\u{200c}d",
    ),
    (
        "\u{646}\u{645}\u{6cc}\u{200c}\u{62e} \u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
        "\u{646}\u{645}\u{6cc}\u{200c}\u{62e} \u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
    ),
];

#[cfg(test)]
mod tests;
