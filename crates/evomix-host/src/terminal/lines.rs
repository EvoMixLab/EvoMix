//! Turns the cells of the emulator into the text and styles that a view draws.

use alacritty_terminal::grid::Row;
use alacritty_terminal::term::cell::{Cell as TermCell, Flags, Hyperlink};
use alacritty_terminal::vte::ansi::{Color as TermColor, NamedColor};
use evomix_protocol::terminal::{Color, Line, Run, Style};

/// How many bytes the addresses in one line may have together. The emulator keeps an address once
/// for all letters of a link, but each run has a copy of its own. Later links are left out.
const ADDRESSES_PER_LINE: usize = 64 << 10;

/// A row as a view draws it. Cells with the same style and link are one run, and blank cells at the
/// end are left out.
pub(super) fn line_of(row: &Row<TermCell>) -> Line {
    let cells = &row[..];
    let end = (0..cells.len()).rfind(|&column| !is_blank(cells, column));
    let mut runs: Vec<Run> = Vec::new();
    let mut last_link = None;
    let mut room = ADDRESSES_PER_LINE;
    for column in 0..end.map_or(0, |last| last + 1) {
        let Some((letter, marks)) = letter_at(cells, column) else {
            continue;
        };
        let cell = &cells[column];
        let style = style_of(cell);
        let link = cell.hyperlink();
        // The mark that turns a symbol of one cell into a picture would cut the picture in half.
        let wide = cell.flags.contains(Flags::WIDE_CHAR);
        let marks = marks.iter().filter(|&&mark| wide || mark != '\u{fe0f}');
        let characters = std::iter::once(&letter).chain(marks);
        match runs.last_mut() {
            Some(run) if run.style == style && link == last_link => run.text.extend(characters),
            _ => {
                let address = link.as_ref().map(Hyperlink::uri);
                let address = address.filter(|address| address.len() <= room);
                room -= address.map_or(0, str::len);
                runs.push(Run {
                    text: characters.collect(),
                    style,
                    link: address.map(str::to_owned),
                });
            }
        }
        last_link = link;
    }
    Line { runs }
}

/// The letter of a cell with its marks, or `None` for the second half of a wide letter. A tab is a
/// blank.
///
/// A program can delete one half of a wide letter, and the emulator keeps the other half. That is a
/// blank as well, or else the rest of the row would move to another column.
pub(super) fn letter_at(cells: &[TermCell], column: usize) -> Option<(char, &[char])> {
    let flags = |column: usize| cells.get(column).map_or(Flags::empty(), |cell| cell.flags);
    let is_first = |column| flags(column).contains(Flags::WIDE_CHAR);
    let is_second = |column| flags(column).contains(Flags::WIDE_CHAR_SPACER);
    if is_second(column) && column > 0 && is_first(column - 1) {
        return None;
    }
    if is_second(column) || is_first(column) && !is_second(column + 1) {
        return Some((' ', &[]));
    }
    let cell = &cells[column];
    let letter = if cell.c == '\t' { ' ' } else { cell.c };
    Some((letter, cell.zerowidth().unwrap_or_default()))
}

pub(super) fn style_of(cell: &TermCell) -> Style {
    let flags = cell.flags;
    Style {
        bold: flags.contains(Flags::BOLD),
        dim: flags.contains(Flags::DIM),
        italic: flags.contains(Flags::ITALIC),
        underlined: flags.intersects(Flags::ALL_UNDERLINES),
        struck_through: flags.contains(Flags::STRIKEOUT),
        inverse: flags.contains(Flags::INVERSE),
        hidden: flags.contains(Flags::HIDDEN),
        text: color_of(cell.fg),
        background: color_of(cell.bg),
    }
}

fn is_blank(cells: &[TermCell], column: usize) -> bool {
    let cell = &cells[column];
    letter_at(cells, column).is_none_or(|(letter, marks)| letter == ' ' && marks.is_empty())
        && cell.bg == TermColor::Named(NamedColor::Background)
        && !cell
            .flags
            .intersects(Flags::INVERSE | Flags::ALL_UNDERLINES | Flags::STRIKEOUT)
        && cell.hyperlink().is_none()
}

/// The colors 0 to 15 and the 256 indexed colors are numbers; the colors of the program's own
/// choice are exact. The other named colors belong to the theme.
fn color_of(color: TermColor) -> Option<Color> {
    match color {
        TermColor::Named(named) if (named as usize) < 16 => Some(Color::Numbered(named as u8)),
        TermColor::Named(_) => None,
        TermColor::Indexed(index) => Some(Color::Numbered(index)),
        TermColor::Spec(rgb) => Some(Color::Exact {
            red: rgb.r,
            green: rgb.g,
            blue: rgb.b,
        }),
    }
}
