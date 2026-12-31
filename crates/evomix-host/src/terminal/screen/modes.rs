//! The modes that the program has set: what it wants from the mouse, the paste and the cursor keys.

use alacritty_terminal::term::TermMode;
use evomix_protocol::terminal::Wants;

use super::Screen;

/// What the program wants to hear about the mouse, and in which form (modes 1000, 1002, 1003, 1005
/// and 1006).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::terminal) struct MouseModes {
    pub clicks: bool,
    pub drags: bool,
    pub moves: bool,
    pub as_text: bool,
    pub as_utf8: bool,
    /// The wheel sends arrow keys: the second screen is on, the program does not ask for the mouse,
    /// and mode 1007 is on.
    pub wheel_is_arrows: bool,
}

impl Screen {
    /// What the program wants from the terminal, which a view must send it.
    pub(in crate::terminal) fn wants(&self) -> Wants {
        let mouse = self.mouse();
        let mode = self.term.mode();
        Wants {
            mouse: mouse.clicks || mouse.drags || mouse.moves,
            full_screen: self.is_full_screen(),
            marked_paste: mode.contains(TermMode::BRACKETED_PASTE),
            application_arrows: mode.contains(TermMode::APP_CURSOR),
        }
    }

    pub(in crate::terminal) fn mouse(&self) -> MouseModes {
        let mode = *self.term.mode();
        let asked = mode.intersects(TermMode::MOUSE_MODE);
        MouseModes {
            clicks: mode.contains(TermMode::MOUSE_REPORT_CLICK),
            drags: mode.contains(TermMode::MOUSE_DRAG),
            moves: mode.contains(TermMode::MOUSE_MOTION),
            as_text: mode.contains(TermMode::SGR_MOUSE),
            as_utf8: mode.contains(TermMode::UTF8_MOUSE),
            wheel_is_arrows: self.is_full_screen()
                && mode.contains(TermMode::ALTERNATE_SCROLL)
                && !asked,
        }
    }

    pub(in crate::terminal) fn cursor_is_shown(&self) -> bool {
        self.term.mode().contains(TermMode::SHOW_CURSOR)
    }
}
