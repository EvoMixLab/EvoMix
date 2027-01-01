//! Where the letters are that nsh shows.

use std::ops::Range;

use nsh_base::theme;
use nsh_core::element::{ScrollEvent, font_scale, measure_text, watch_scroll};
use nsh_core::geometry::{point, size};
use nsh_core::prelude::*;
use nsh_core::{NodeId, css_font_families};

pub(super) const LETTERS: Points = px(12.0);
pub(super) const ROW: Points = px(14.0);
/// What is free around the lines.
pub(super) const MARGIN: Points = px(8.0);

/// From one node that nsh makes to the next one.
const NEXT: NodeId = 2;

/// Follows the lines of a terminal as somebody scrolls.
#[derive(Clone, Copy)]
pub(super) struct Lines {
    scrolled: Signal<Option<ScrollEvent>>,
    letter_width: Memo<f32>,
}

impl Lines {
    /// nsh does not give access to the list with the lines. It makes a whole view first and then
    /// what is in the terminal, so the list comes right after the last node of our view. `moved`
    /// hears when the lines are in another place.
    pub fn after(last: ElementRef, moved: impl Fn() + 'static) -> Self {
        let scrolled = signal(None);
        watch_scroll(
            move || Some(last.node()? + NEXT),
            move |event| {
                scrolled.set(Some(*event));
                moved();
            },
        );
        Self {
            scrolled,
            letter_width: computed(letter_width),
        }
    }

    pub fn row_height(&self) -> f32 {
        ROW.0 * font_scale()
    }

    /// Where this many lines are. `None` before nsh has drawn anything.
    pub fn place(&self, count: usize) -> Option<Place> {
        let scrolled = self.scrolled.get_untracked()?;
        let row_height = self.row_height();
        // Lines that do not fill the list are at its bottom.
        let free = (scrolled.size.height.0 - count as f32 * row_height).max(0.0);
        Some(Place {
            top: MARGIN.0 + free - scrolled.offset.y.0,
            row_height,
            letter_width: self.letter_width.get_untracked(),
        })
    }
}

/// As nsh finds it for its terminal.
fn letter_width() -> f32 {
    let font = theme().font_mono.clone();
    let families = css_font_families(font.as_deref().unwrap_or("monospace"));
    let letters = LETTERS.0 * font_scale();
    measure_text(&format!("{letters}px {families}"), "0000000000").0 / 10.0
}

/// Everything in points, from the top left corner of the view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Place {
    /// The top edge of the first line, which can be far above the view.
    top: f32,
    row_height: f32,
    letter_width: f32,
}

impl Place {
    /// The line and the column at this point. There need not be any.
    pub fn at(&self, point: Point<Points>) -> (i64, i64) {
        let line = (point.y.0 - self.top) / self.row_height;
        let column = (point.x - MARGIN).0 / self.letter_width;
        (line.floor() as i64, column.floor() as i64)
    }

    pub fn bounds(&self, line: usize, columns: &Range<usize>) -> Bounds<Points> {
        let top = self.top + line as f32 * self.row_height;
        let left = MARGIN.0 + columns.start as f32 * self.letter_width;
        let width = columns.len() as f32 * self.letter_width;
        Bounds {
            origin: point(px(left), px(top)),
            size: size(px(width), px(self.row_height)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_and_its_letter() {
        let place = Place {
            top: -272.0,
            row_height: 14.0,
            letter_width: 6.5,
        };
        let cases = [
            ((8.0, 8.0), (20, 0)),
            ((14.4, 21.9), (20, 0)),
            ((14.5, 22.0), (21, 1)),
            ((7.9, 7.9), (19, -1)),
            ((8.0, -272.1), (-1, 0)),
        ];
        for ((x, y), expected) in cases {
            assert_eq!(place.at(point(px(x), px(y))), expected, "{x}, {y}");
        }
        let bounds = place.bounds(21, &(1..4));
        assert_eq!(bounds.origin, point(px(14.5), px(22.0)));
        assert_eq!(bounds.size, size(px(19.5), px(14.0)));
        assert_eq!(place.at(bounds.center()), (21, 2));
    }
}
