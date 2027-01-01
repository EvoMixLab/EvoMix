//! The colors of a terminal. A program chooses them without knowing what is behind its text here,
//! so text that nobody could read becomes darker or lighter.

use std::sync::LazyLock;

use evomix_protocol::terminal::{Color, Style};
use nsh_base::{TerminalColor, TerminalStyle, theme};
use nsh_core::element::{color, dark};

/// The least contrast between text and what is behind it, as WCAG 2.2 wants it.
const READABLE: f32 = 4.5;
/// How far dim text is on its way to the color behind it, in percent.
const DIM: u16 = 40;
const BLACK: Rgb = Rgb([0; 3]);
const WHITE: Rgb = Rgb([255; 3]);

/// Black, red, green, yellow, blue, magenta, cyan and white, and then the bright ones. In OKLCH all
/// colors of a row have the same lightness: 0.50 and 0.58, and on a dark background 0.72 and 0.82.
const LIGHT: [u32; 16] = [
    0x262626, 0xb02b27, 0x057836, 0x7e5e01, 0x1f5dc2, 0x913797, 0x06717a, 0x808080, //
    0x636363, 0xcb473f, 0x079343, 0x9a7403, 0x3876dd, 0xaa50b1, 0x068b96, 0xa4a4a4,
];
const DARK: [u32; 16] = [
    0x4d4d4d, 0xfd7468, 0x3fc168, 0xce9c09, 0x6ea4fe, 0xd97bde, 0x09bac9, 0xcecece, //
    0x808080, 0xfeaba1, 0x65e287, 0xf6ba00, 0xa2c5ff, 0xf99cff, 0x00ddef, 0xf5f5f5,
];

/// The light that each value of a channel stands for.
static LIGHT_OF: LazyLock<[f32; 256]> = LazyLock::new(|| {
    std::array::from_fn(|value| {
        let value = value as f32 / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    })
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Rgb(pub [u8; 3]);

/// What the colors of a program mean here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Palette {
    /// The usual color of text, and of what is behind it.
    pub text: Rgb,
    pub background: Rgb,
    pub is_dark: bool,
}

impl Palette {
    /// The colors of the app as it looks now.
    pub fn of_the_app() -> Self {
        let theme = theme();
        let now = |both| {
            let [red, green, blue, _] = nsh_core::Color::from(color(both)).0.to_be_bytes();
            Rgb([red, green, blue])
        };
        Self {
            text: now(theme.foreground),
            background: now(theme.background),
            is_dark: dark(),
        }
    }

    /// The style as nsh has to draw it: with the colors that are seen, so nothing is dim or inverse
    /// any more. Without a color of its own it has the usual one.
    pub fn draw(&self, style: &Style) -> TerminalStyle {
        let seen = |color: Option<Color>, usual| color.map_or(usual, |color| self.seen(color));
        let mut text = seen(style.text, self.text);
        let mut background = seen(style.background, self.background);
        if style.inverse {
            std::mem::swap(&mut text, &mut background);
        }
        if style.dim {
            text = text.toward(background, DIM);
        }
        let text = text.readable_on(background);
        let mut drawn = TerminalStyle::default();
        drawn.fg = (text != self.text).then(|| text.exact());
        drawn.bg = (background != self.background).then(|| background.exact());
        drawn.bold = style.bold;
        drawn.italic = style.italic;
        drawn.underline = style.underlined;
        drawn.strikethrough = style.struck_through;
        drawn.hidden = style.hidden;
        drawn
    }

    fn seen(&self, color: Color) -> Rgb {
        let sixteen = if self.is_dark { DARK } else { LIGHT };
        match color {
            Color::Exact { red, green, blue } => Rgb([red, green, blue]),
            Color::Numbered(number @ 0..=15) => {
                let [_, red, green, blue] = sixteen[usize::from(number)].to_be_bytes();
                Rgb([red, green, blue])
            }
            // A cube of 6 by 6 by 6 colors, and then 24 grays, as in xterm.
            Color::Numbered(number @ 16..=231) => {
                let place = number - 16;
                let level = |step: u8| if step == 0 { 0 } else { 55 + step * 40 };
                Rgb([place / 36, place / 6 % 6, place % 6].map(level))
            }
            Color::Numbered(number) => Rgb([8 + (number - 232) * 10; 3]),
        }
    }
}

impl Rgb {
    fn exact(self) -> TerminalColor {
        let [red, green, blue] = self.0;
        TerminalColor::Rgb(red, green, blue)
    }

    /// The color after so many percent of the way to another one.
    fn toward(self, other: Self, percent: u16) -> Self {
        Self(std::array::from_fn(|channel| {
            let (from, to) = (self.0[channel], other.0[channel]);
            ((u16::from(from) * (100 - percent) + u16::from(to) * percent) / 100) as u8
        }))
    }

    /// This color, or the nearest one on its way to black or white that can be read.
    fn readable_on(self, background: Self) -> Self {
        if self.contrast(background) >= READABLE {
            return self;
        }
        let end = if background.contrast(BLACK) > background.contrast(WHITE) {
            BLACK
        } else {
            WHITE
        };
        let mut way = (1..=100).map(|percent| self.toward(end, percent));
        way.find(|color| color.contrast(background) >= READABLE)
            .unwrap_or(end)
    }

    /// The contrast of WCAG 2.2: 1 for the same color, and 21 for black on white.
    fn contrast(self, other: Self) -> f32 {
        let light = |color: Self| {
            let [red, green, blue] = color.0.map(|value| LIGHT_OF[usize::from(value)]);
            0.2126 * red + 0.7152 * green + 0.0722 * blue + 0.05
        };
        let (one, two) = (light(self), light(other));
        one.max(two) / one.min(two)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IN_LIGHT: Palette = Palette {
        text: Rgb([0x26; 3]),
        background: WHITE,
        is_dark: false,
    };
    const IN_DARK: Palette = Palette {
        text: Rgb([0xf5; 3]),
        background: Rgb([0x0f; 3]),
        is_dark: true,
    };

    /// The colors that are seen, text first.
    fn seen(palette: &Palette, style: &Style) -> (Rgb, Rgb) {
        let drawn = palette.draw(style);
        let exact = |color, usual| match color {
            Some(TerminalColor::Rgb(red, green, blue)) => Rgb([red, green, blue]),
            Some(TerminalColor::Indexed(number)) => panic!("color {number} is not exact"),
            None => usual,
        };
        assert!(!drawn.dim && !drawn.inverse, "nsh would do it once more");
        (
            exact(drawn.fg, palette.text),
            exact(drawn.bg, palette.background),
        )
    }

    fn on(text: Option<Color>, background: Option<Color>) -> Style {
        Style {
            text,
            background,
            ..Style::default()
        }
    }

    #[test]
    fn black_on_white_has_a_contrast_of_21() {
        assert!((BLACK.contrast(WHITE) - 21.0).abs() < 0.01);
        assert!((WHITE.contrast(WHITE) - 1.0).abs() < 0.01);
        // The darkest gray on white that still counts as readable, from the explanations of WCAG.
        assert!((4.5..4.6).contains(&Rgb([0x76; 3]).contrast(WHITE)));
        assert!(Rgb([0x77; 3]).contrast(WHITE) < 4.5);
    }

    #[test]
    fn text_can_always_be_read() {
        let all = || (0..=255).map(|number| Some(Color::Numbered(number)));
        let sixteen = || (0..16).map(|number| Some(Color::Numbered(number)));
        for palette in [IN_LIGHT, IN_DARK] {
            let usual = all().map(|text| (text, None));
            let on_sixteen = sixteen().flat_map(|back| all().map(move |text| (text, back)));
            let without_text = all().map(|back| (None, back));
            for (text, background) in usual.chain(on_sixteen).chain(without_text) {
                for (dim, inverse) in [(false, false), (true, false), (false, true), (true, true)] {
                    let style = Style {
                        dim,
                        inverse,
                        ..on(text, background)
                    };
                    let (text, background) = seen(&palette, &style);
                    let contrast = text.contrast(background);
                    assert!(contrast >= READABLE, "{contrast} for {style:?}");
                }
            }
        }
    }

    #[test]
    fn what_can_be_read_stays_as_the_program_wants_it() {
        let exact = Color::Exact {
            red: 0xb0,
            green: 0x2b,
            blue: 0x27,
        };
        for red in [Color::Numbered(1), exact] {
            let (text, background) = seen(&IN_LIGHT, &on(Some(red), None));
            assert_eq!(text, Rgb([0xb0, 0x2b, 0x27]));
            assert_eq!(background, WHITE);
        }
        let (text, _) = seen(&IN_DARK, &on(Some(Color::Numbered(1)), None));
        assert_eq!(text, Rgb([0xfd, 0x74, 0x68]));
    }

    #[test]
    fn the_colors_after_the_first_16_are_those_of_xterm() {
        let cases = [
            (16, [0, 0, 0]),
            (21, [0, 0, 255]),
            (110, [135, 175, 215]),
            (196, [255, 0, 0]),
            (231, [255, 255, 255]),
            (232, [8, 8, 8]),
            (255, [238, 238, 238]),
        ];
        for (number, expected) in cases {
            assert_eq!(IN_LIGHT.seen(Color::Numbered(number)), Rgb(expected));
        }
    }

    #[test]
    fn inverse_swaps_the_colors_and_dim_text_is_nearer_to_what_is_behind_it() {
        let inverse = Style {
            inverse: true,
            ..on(Some(Color::Numbered(1)), None)
        };
        let (text, background) = seen(&IN_LIGHT, &inverse);
        assert_eq!((text, background), (WHITE, Rgb([0xb0, 0x2b, 0x27])));

        let dim = Style {
            dim: true,
            ..Style::default()
        };
        // 0x26 is 38: 60 % of it and 40 % of 255 are 124, which is too light to read.
        let (text, background) = seen(&IN_LIGHT, &dim);
        assert!((4.5..4.7).contains(&text.contrast(background)), "{text:?}");
        let (text, _) = seen(&IN_DARK, &dim);
        assert_eq!(text, Rgb([153; 3]), "60 % of 245 and 40 % of 15");
    }

    #[test]
    fn a_style_without_colors_has_those_of_the_app() {
        for palette in [IN_LIGHT, IN_DARK] {
            let drawn = palette.draw(&Style::default());
            assert!(drawn == TerminalStyle::default());
        }
    }

    #[test]
    fn everything_else_of_a_style_stays() {
        type Change = (fn(&mut Style), fn(&TerminalStyle) -> bool);
        let changes: [Change; 5] = [
            (|style| style.bold = true, |drawn| drawn.bold),
            (|style| style.italic = true, |drawn| drawn.italic),
            (|style| style.underlined = true, |drawn| drawn.underline),
            (
                |style| style.struck_through = true,
                |drawn| drawn.strikethrough,
            ),
            (|style| style.hidden = true, |drawn| drawn.hidden),
        ];
        for (index, (change, _)) in changes.iter().enumerate() {
            let mut style = Style::default();
            change(&mut style);
            let drawn = IN_LIGHT.draw(&style);
            for (other, (_, has)) in changes.iter().enumerate() {
                assert_eq!(has(&drawn), index == other, "change {index}, {other}");
            }
        }
    }
}
