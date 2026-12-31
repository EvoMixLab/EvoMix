use std::ops::Range;

use serde::{Deserialize, Serialize};

/// What is new on the screen of a terminal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    /// For the next call.
    pub revision: u64,
    pub columns: u16,
    pub rows: u16,
    /// The rows that have changed, with their number from the top.
    pub changed: Vec<(u16, Line)>,
    /// `None` while the program hides it.
    pub cursor: Option<Cell>,
    /// Where text goes in. A program that draws its own cursor hides the real one, but still moves
    /// it.
    pub input: Cell,
    /// The numbers of the lines above the screen that can be read. New lines get higher numbers. If
    /// none of the lines that a view knows are left, they were wrapped again or cleared.
    pub above: Range<u64>,
    pub wants: Wants,
    /// What somebody has typed has been waiting for more than half a second, because a message goes
    /// in. The view says so.
    pub text_waits: bool,
    /// No program runs. This is the last screen, or an empty one.
    pub ended: bool,
}

impl Frame {
    /// Puts a newer frame on top of this one. So a view that began with the whole screen always has
    /// all of it.
    pub fn update(&mut self, newer: Frame) {
        let mut rows = std::mem::take(&mut self.changed);
        rows.retain(|(row, _)| *row < newer.rows);
        for (row, line) in newer.changed {
            match rows.binary_search_by_key(&row, |(known, _)| *known) {
                Ok(index) => rows[index].1 = line,
                Err(index) => rows.insert(index, (row, line)),
            }
        }
        *self = Frame {
            changed: rows,
            ..newer
        };
    }
}

/// A place on the screen, counted from the top left.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    pub column: u16,
    pub row: u16,
}

/// What the program has asked for.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Wants {
    /// Clicks, dragging and the wheel.
    pub mouse: bool,
    /// The whole screen, without lines above it.
    pub full_screen: bool,
    /// Pasted text between marks (bracketed paste), so that a line break in it is no Return.
    pub marked_paste: bool,
    /// The other codes for the arrow keys.
    pub application_arrows: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub runs: Vec<Run>,
}

/// Text in one style. The emulator and the view both take the width of a letter from the crate
/// `unicode-width`, so a run does not need to say how many cells it fills. A symbol that is one
/// cell wide comes without U+FE0F.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub text: String,
    pub style: Style,
    pub link: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Style {
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underlined: bool,
    pub struck_through: bool,
    pub inverse: bool,
    pub hidden: bool,
    /// `None` is the usual color.
    pub text: Option<Color>,
    pub background: Option<Color>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Color {
    Numbered(u8),
    Exact { red: u8, green: u8, blue: u8 },
}

/// What a person does in a terminal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Input {
    /// One key or typed text, such as "a" or "\x1b[A".
    Keys(String),
    /// Return with Shift or Option. The host knows what the program takes for a line break.
    LineBreak,
    /// Pasted or dropped text. The host cleans it and puts it into marks if the program wants that.
    Paste(String),
    /// For a program that wants the mouse. The host leaves out what it has not asked for, such as
    /// moves without a button. The wheel also counts in a program that uses the whole screen
    /// without the mouse: it gets arrow keys.
    Mouse {
        action: MouseAction,
        at: Cell,
        shift: bool,
        option: bool,
        control: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum MouseAction {
    Press(Button),
    Release(Button),
    Move(Option<Button>),
    /// Rows to scroll. Below zero: to what is older.
    Wheel {
        lines: i16,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    Left,
    Middle,
    Right,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_line() -> Line {
        let style = Style {
            bold: true,
            text: Some(Color::Numbered(1)),
            background: Some(Color::Exact {
                red: 1,
                green: 2,
                blue: 3,
            }),
            ..Style::default()
        };
        Line {
            runs: vec![Run {
                text: "x".to_owned(),
                style,
                link: Some("https://a.example".to_owned()),
            }],
        }
    }

    #[test]
    fn a_frame_survives_json() -> Result<(), serde_json::Error> {
        let frame = Frame {
            revision: 7,
            columns: 200,
            rows: 50,
            changed: vec![(3, one_line())],
            cursor: Some(Cell { column: 2, row: 3 }),
            input: Cell { column: 2, row: 3 },
            above: 0..5,
            wants: Wants {
                mouse: true,
                full_screen: false,
                marked_paste: true,
                application_arrows: false,
            },
            text_waits: false,
            ended: false,
        };
        let json = serde_json::to_string(&frame)?;
        assert_eq!(serde_json::from_str::<Frame>(&json)?, frame);
        Ok(())
    }

    #[test]
    fn json_has_the_form_that_events_have() -> Result<(), serde_json::Error> {
        let at = Cell { column: 4, row: 9 };
        let mouse = |action| Input::Mouse {
            action,
            at,
            shift: false,
            option: true,
            control: false,
        };
        let mouse_json = |action: &str| {
            format!(
                r#"{{"type":"mouse","data":{{"action":{action},"at":{{"column":4,"row":9}},"shift":false,"option":true,"control":false}}}}"#
            )
        };
        let cases = [
            (
                Input::Keys("a".to_owned()),
                r#"{"type":"keys","data":"a"}"#.to_owned(),
            ),
            (Input::LineBreak, r#"{"type":"line_break"}"#.to_owned()),
            (
                mouse(MouseAction::Press(Button::Left)),
                mouse_json(r#"{"type":"press","data":"left"}"#),
            ),
            (
                mouse(MouseAction::Wheel { lines: -3 }),
                mouse_json(r#"{"type":"wheel","data":{"lines":-3}}"#),
            ),
        ];
        for (input, json) in cases {
            assert_eq!(serde_json::to_string(&input)?, json);
            assert_eq!(serde_json::from_str::<Input>(&json)?, input);
        }
        let color = serde_json::to_string(&Color::Numbered(1))?;
        assert_eq!(color, r#"{"type":"numbered","data":1}"#);
        Ok(())
    }

    fn text(text: &str) -> Line {
        Line {
            runs: vec![Run {
                text: text.to_owned(),
                style: Style::default(),
                link: None,
            }],
        }
    }

    fn blank() -> Line {
        Line { runs: Vec::new() }
    }

    fn frame(revision: u64, rows: u16, changed: Vec<(u16, Line)>) -> Frame {
        Frame {
            revision,
            columns: 80,
            rows,
            changed,
            cursor: None,
            input: Cell { column: 0, row: 0 },
            above: 0..0,
            wants: Wants {
                mouse: false,
                full_screen: false,
                marked_paste: false,
                application_arrows: false,
            },
            text_waits: false,
            ended: false,
        }
    }

    #[test]
    fn an_update_puts_the_newer_rows_on_top() {
        let mut view = frame(1, 3, vec![(0, text("a")), (1, text("b")), (2, text("c"))]);
        view.update(frame(2, 2, vec![(1, text("B"))]));
        let smaller = frame(2, 2, vec![(0, text("a")), (1, text("B"))]);
        assert!(view == smaller, "rows after a smaller screen");
        view.update(frame(3, 4, vec![(2, blank()), (3, text("d"))]));
        let larger = frame(
            3,
            4,
            vec![(0, text("a")), (1, text("B")), (2, blank()), (3, text("d"))],
        );
        assert!(view == larger, "rows after a larger screen");
    }

    #[test]
    fn a_newer_row_goes_before_the_rows_that_are_known() {
        let mut view = frame(1, 3, vec![(2, text("c"))]);
        view.update(frame(2, 3, vec![(0, text("a"))]));
        let expected = frame(2, 3, vec![(0, text("a")), (2, text("c"))]);
        assert!(view == expected, "row 0 comes before row 2");
    }

    #[test]
    fn everything_but_the_rows_is_the_newer_frame() {
        let mut view = frame(1, 2, vec![(0, text("a"))]);
        let newer = Frame {
            cursor: Some(Cell { column: 3, row: 1 }),
            input: Cell { column: 3, row: 1 },
            above: 4..9,
            text_waits: true,
            ended: true,
            ..frame(5, 2, Vec::new())
        };
        view.update(newer);
        assert!(view.revision == 5, "the revision of the newer frame");
        assert!(
            view.cursor == Some(Cell { column: 3, row: 1 }),
            "the cursor"
        );
        assert!(view.input == Cell { column: 3, row: 1 }, "the input");
        assert!(view.above == (4..9), "the lines above");
        assert!(view.text_waits && view.ended, "the flags");
        assert!(
            view.changed.len() == 1,
            "the row that is not in the newer frame stays"
        );
    }
}
