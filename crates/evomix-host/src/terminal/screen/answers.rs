//! What the emulator says back: the answers to the program's questions, the colors of the theme,
//! and the title.

use alacritty_terminal::event::Event;
use alacritty_terminal::vte::ansi::{NamedColor, Rgb};

use super::Screen;
use crate::terminal::filter::answers::may_pass;

impl Screen {
    /// Takes the answers of the emulator since the last call, and keeps the title it has set.
    pub(super) fn drain(&mut self) -> Vec<u8> {
        let mut answers = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::PtyWrite(text) => {
                    if may_pass(&text) {
                        answers.extend_from_slice(text.as_bytes());
                    }
                }
                Event::ColorRequest(index, format) => {
                    if let Some(color) = self.theme_color(index) {
                        answers.extend_from_slice(format(color).as_bytes());
                    }
                }
                Event::Title(title) => self.title = title,
                Event::ResetTitle => self.title.clear(),
                _ => {}
            }
        }
        answers
    }

    /// The color that answers a question about the text, the background or the cursor (OSC 10 to
    /// 12).
    fn theme_color(&self, index: usize) -> Option<Rgb> {
        let text_level: u8 = if self.dark { 0xff } else { 0x00 };
        let color = |level: u8| Rgb {
            r: level,
            g: level,
            b: level,
        };
        if index == NamedColor::Foreground as usize || index == NamedColor::Cursor as usize {
            Some(color(text_level))
        } else if index == NamedColor::Background as usize {
            Some(color(0xff - text_level))
        } else {
            None
        }
    }
}
