//! What a mouse does, as the program in a terminal hears it.

use std::cell::Cell as Kept;

use evomix_protocol::terminal::{Button, Cell, Input, MouseAction};
use nsh_core::WheelDelta;
use nsh_core::keymap::Modifiers;

/// Tells the program about one mouse. The host leaves out what the program has not asked for.
pub(super) struct Mouse {
    send: Box<dyn Fn(Input)>,
    /// The button that is down.
    held: Kept<Option<Button>>,
    /// Where the program saw the mouse last.
    last: Kept<Option<Cell>>,
    /// What a trackpad has moved beyond the last whole row.
    rest: Kept<f32>,
}

impl Mouse {
    pub fn new(send: impl Fn(Input) + 'static) -> Self {
        Self {
            send: Box::new(send),
            held: Kept::new(None),
            last: Kept::new(None),
            rest: Kept::new(0.0),
        }
    }

    pub fn press(&self, button: Button, at: Cell, modifiers: Modifiers) {
        self.held.set(Some(button));
        self.tell(MouseAction::Press(button), at, modifiers);
    }

    /// A move within a cell is none for a program.
    pub fn move_to(&self, at: Cell, modifiers: Modifiers) {
        if self.last.get() != Some(at) {
            self.tell(MouseAction::Move(self.held.get()), at, modifiers);
        }
    }

    /// Nothing if no button is down. So it does no harm that nsh reports some releases twice.
    pub fn release(&self, at: Cell, modifiers: Modifiers) {
        if let Some(button) = self.held.take() {
            self.tell(MouseAction::Release(button), at, modifiers);
        }
    }

    /// One step for each row that the fingers move on a trackpad, and at least one for each notch
    /// of a wheel, because macOS reports less than a line when somebody turns it slowly.
    pub fn turn(&self, by: WheelDelta, row_height: f32, at: Cell, modifiers: Modifiers) {
        let rows = match by {
            WheelDelta::Points(points) => {
                let rows = (self.rest.get() + points.y.0) / row_height;
                self.rest.set(rows.fract() * row_height);
                rows.trunc()
            }
            WheelDelta::Lines(lines) if lines.y == 0.0 => 0.0,
            WheelDelta::Lines(lines) => lines.y.signum() * lines.y.abs().round().max(1.0),
        };
        if rows != 0.0 {
            let lines = rows as i16;
            self.tell(MouseAction::Wheel { lines }, at, modifiers);
        }
    }

    fn tell(&self, action: MouseAction, at: Cell, modifiers: Modifiers) {
        self.last.set(Some(at));
        (self.send)(Input::Mouse {
            action,
            at,
            shift: modifiers.shift,
            option: modifiers.alt,
            control: modifiers.ctrl,
        });
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use nsh_core::geometry::{point, px};

    use super::*;

    const AT: Cell = Cell { column: 3, row: 4 };
    const NEXT: Cell = Cell { column: 4, row: 4 };

    /// What a program hears while this is done.
    fn heard(act: impl FnOnce(&Mouse)) -> Vec<(MouseAction, Cell)> {
        let heard = Rc::new(RefCell::new(Vec::new()));
        let hears = Rc::clone(&heard);
        let mouse = Mouse::new(move |input| {
            if let Input::Mouse { action, at, .. } = input {
                hears.borrow_mut().push((action, at));
            }
        });
        act(&mouse);
        heard.take()
    }

    /// The steps that these movements of a wheel or a trackpad make.
    fn steps(movements: &[WheelDelta]) -> Vec<i16> {
        let heard = heard(|mouse| {
            for by in movements {
                mouse.turn(*by, 14.0, AT, Modifiers::default());
            }
        });
        let lines = heard.into_iter().filter_map(|(action, _)| match action {
            MouseAction::Wheel { lines } => Some(lines),
            _ => None,
        });
        lines.collect()
    }

    fn points(y: f32) -> WheelDelta {
        WheelDelta::Points(point(px(0.0), px(y)))
    }

    fn notch(y: f32) -> WheelDelta {
        WheelDelta::Lines(point(0.0, y))
    }

    #[test]
    fn a_move_counts_once_for_each_cell_and_a_release_only_after_a_press() {
        let none = Modifiers::default();
        let heard = heard(|mouse| {
            mouse.release(AT, none);
            mouse.move_to(AT, none);
            mouse.move_to(AT, none);
            mouse.press(Button::Left, AT, none);
            mouse.move_to(AT, none);
            mouse.move_to(NEXT, none);
            mouse.release(NEXT, none);
            mouse.release(NEXT, none);
            mouse.move_to(AT, none);
        });
        let expected = [
            (MouseAction::Move(None), AT),
            (MouseAction::Press(Button::Left), AT),
            (MouseAction::Move(Some(Button::Left)), NEXT),
            (MouseAction::Release(Button::Left), NEXT),
            (MouseAction::Move(None), AT),
        ];
        assert_eq!(heard, expected);
    }

    #[test]
    fn points_of_a_trackpad_add_up_to_rows() {
        assert_eq!(steps(&[points(28.0)]), [2]);
        assert_eq!(steps(&[points(5.0), points(5.0), points(5.0)]), [1]);
        assert_eq!(steps(&[points(20.0), points(8.0)]), [1, 1]);
        assert_eq!(steps(&[points(-13.0), points(-2.0)]), [-1]);
        assert!(steps(&[points(10.0), points(-10.0), points(13.0)]).is_empty());
    }

    #[test]
    fn each_notch_of_a_wheel_is_a_step() {
        assert_eq!(steps(&[notch(0.1), notch(-0.1)]), [1, -1]);
        assert_eq!(steps(&[notch(3.0), notch(-2.4)]), [3, -2]);
        assert!(steps(&[notch(0.0)]).is_empty());
    }
}
