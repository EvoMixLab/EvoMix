use evomix_protocol::terminal::{Cell, Frame, Wants};
use fastrand::Rng;

use super::Frames;
use crate::terminal::Screen;
use crate::terminal::made_up::piece;

/// A view's copy of the screen. It has none before its first question.
type View = Option<Frame>;

/// Styles and text that a program may write between two pieces of its output.
const STYLED: &[&[u8]] = &[
    b"\x1b[1mbold\x1b[0m\r\n",
    b"\x1b[0;31;42mred\x1b[0m\r\n",
    b"\x1b[3;4;7minverse\x1b[0m",
    b"\x1b[0m",
];

fn read(screen: &mut Screen, bytes: &[u8]) {
    assert!(screen.read(bytes).is_ok(), "the output is read");
}

fn frame_of(frames: &Frames, since: u64) -> Result<Frame, String> {
    frames
        .after(since)
        .ok_or_else(|| format!("nothing is newer than {since}"))
}

fn numbers(frame: &Frame) -> Vec<u16> {
    frame.changed.iter().map(|(row, _)| *row).collect()
}

/// What a view does when it asks: the host takes what is new, and the view puts what is newer on
/// top of its copy.
fn ask(frames: &mut Frames, screen: &mut Screen, view: &mut View, text_waits: bool) {
    frames.take(screen, text_waits);
    let since = view.as_ref().map_or(0, |frame| frame.revision);
    if let Some(newer) = frames.after(since) {
        if let Some(frame) = view.as_mut() {
            frame.update(newer);
        } else {
            *view = Some(newer);
        }
    }
}

#[test]
fn every_view_ends_up_with_the_screen_of_the_host() -> Result<(), String> {
    for seed in 0..1000_u64 {
        let mut rng = Rng::with_seed(seed);
        let (mut columns, mut rows) = (40, 10);
        let mut screen = Screen::new(columns, rows, 1000);
        let mut frames = Frames::new(columns, rows);
        let mut views: [View; 3] = [None, None, None];
        let mut number = 0;
        for _ in 0..10 {
            if rng.u8(..6) == 0 {
                (columns, rows) = (20 + rng.u16(..30), 5 + rng.u16(..15));
                assert!(screen.resize(columns, rows).is_ok(), "seed {seed}");
            }
            let mut bytes = piece(&mut rng, &mut number, true, seed % 8 == 0);
            if rng.bool() {
                bytes.extend_from_slice(STYLED[rng.usize(..STYLED.len())]);
            }
            let mut rest = bytes.as_slice();
            while !rest.is_empty() {
                let (now, later) = rest.split_at(1 + rng.usize(..rest.len()));
                read(&mut screen, now);
                rest = later;
                if rng.u8(..4) == 0 {
                    let view = &mut views[rng.usize(..3)];
                    ask(&mut frames, &mut screen, view, rng.bool());
                }
            }
        }
        for view in &mut views {
            ask(&mut frames, &mut screen, view, false);
        }
        let whole = frame_of(&frames, 0)?;
        assert!(whole.above == screen.above(), "seed {seed}");
        for view in &views {
            let frame = view
                .as_ref()
                .ok_or_else(|| format!("seed {seed}: no frame"))?;
            assert!(
                *frame == whole,
                "seed {seed}: the copy differs from the host"
            );
            assert!(
                frame.changed.len() == usize::from(screen.rows()),
                "seed {seed}"
            );
            for (row, line) in &frame.changed {
                let now = screen.line(i32::from(*row));
                assert!(*line == now, "seed {seed}, row {row}");
            }
        }
    }
    Ok(())
}

#[test]
fn only_rows_that_differ_are_sent() -> Result<(), String> {
    let mut screen = Screen::new(200, 50, 0);
    let mut frames = Frames::new(200, 50);
    frames.take(&mut screen, false);
    let known = frame_of(&frames, 0)?;
    read(&mut screen, b"\x1b[3;1Hx");
    frames.take(&mut screen, false);
    let changed = frame_of(&frames, known.revision)?;
    assert!(numbers(&changed) == [2], "only row 2 changed");
    read(&mut screen, b"\x1b[3;1Hx");
    frames.take(&mut screen, false);
    assert!(
        frames.after(changed.revision).is_none(),
        "the same bytes change nothing"
    );
    Ok(())
}

#[test]
fn a_new_width_alone_is_a_change() -> Result<(), String> {
    let mut screen = Screen::new(80, 4, 0);
    let mut frames = Frames::new(80, 4);
    frames.take(&mut screen, false);
    let before = frame_of(&frames, 0)?;
    assert!(screen.resize(60, 4).is_ok(), "the width changes");
    frames.take(&mut screen, false);
    let narrower = frame_of(&frames, before.revision)?;
    assert!(narrower.columns == 60, "the width of the frame");
    assert!(
        narrower.changed.is_empty(),
        "an empty screen has no row to send"
    );
    Ok(())
}

#[test]
fn a_larger_screen_brings_its_new_rows() -> Result<(), String> {
    let mut screen = Screen::new(80, 50, 0);
    let mut frames = Frames::new(80, 50);
    frames.take(&mut screen, false);
    let before = frame_of(&frames, 0)?;
    assert!(screen.resize(80, 40).is_ok(), "the screen gets smaller");
    frames.take(&mut screen, false);
    let smaller = frame_of(&frames, before.revision)?;
    assert!(smaller.rows == 40, "40 rows after the change");
    assert!(screen.resize(80, 50).is_ok(), "the screen gets larger");
    frames.take(&mut screen, false);
    let larger = frame_of(&frames, smaller.revision)?;
    assert!(
        numbers(&larger) == (40..50).collect::<Vec<u16>>(),
        "rows 40 to 49 are new"
    );
    Ok(())
}

#[test]
fn a_view_from_another_time_gets_everything() -> Result<(), String> {
    let mut screen = Screen::new(80, 50, 0);
    let mut frames = Frames::new(80, 50);
    frames.take(&mut screen, false);
    // The beginning, a number of the host before a restart, and one that never was.
    for since in [0, 1_000_000, u64::MAX] {
        let frame = frame_of(&frames, since)?;
        assert!(frame.changed.len() == 50, "all 50 rows after {since}");
    }
    Ok(())
}

#[test]
fn the_last_screen_stays_and_the_next_program_takes_its_place() -> Result<(), String> {
    let output = b"1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n";
    let mut screen = Screen::new(20, 4, 1000);
    read(&mut screen, output);
    let mut frames = Frames::new(20, 4);
    frames.take(&mut screen, false);
    let running = frame_of(&frames, 0)?;
    assert!(!running.ended, "a program runs");
    assert!(!running.above.is_empty(), "lines are above the screen");
    frames.end(&mut screen);
    let ended = frame_of(&frames, running.revision)?;
    assert!(ended.ended, "the program has ended");
    assert!(ended.above.is_empty(), "nothing above can be read");
    assert!(ended.changed.is_empty(), "the rows did not change");
    let last = frame_of(&frames, 0)?;
    assert!(last.changed == running.changed, "the last screen stays");
    let mut next = Screen::new(20, 4, 1000);
    read(&mut next, b"1\r\n2\r\n3\r\n4\r\n5\r\n6\r\nseven");
    frames.take(&mut next, false);
    let again = frame_of(&frames, ended.revision)?;
    assert!(!again.ended, "the next program runs");
    assert!(numbers(&again) == [3], "only the row that differs is sent");
    assert!(again.revision > ended.revision, "the numbers go on");
    Ok(())
}

#[test]
fn before_the_first_program_the_screen_is_empty() -> Result<(), String> {
    let frame = frame_of(&Frames::new(4, 2), 0)?;
    assert!(frame.ended && !frame.text_waits, "no program runs");
    assert!((frame.columns, frame.rows) == (4, 2), "the size");
    assert!(numbers(&frame) == [0, 1], "both rows are there");
    assert!(frame.changed.iter().all(|(_, line)| line.runs.is_empty()));
    // A view that has slept over a restart of the host must not know a new number.
    let begin_of_2026 = 1_767_225_600_000_000;
    assert!(frame.revision > begin_of_2026, "the numbers begin too low");
    Ok(())
}

#[test]
fn after_the_end_nothing_waits_and_nothing_is_wanted() -> Result<(), String> {
    let mut screen = Screen::new(20, 2, 0);
    let mut frames = Frames::new(20, 2);
    read(&mut screen, b"\x1b[?1049h\x1b[?1002h\x1b[?2004h\x1b[?1h");
    frames.take(&mut screen, true);
    let running = frame_of(&frames, 0)?;
    assert!(running.text_waits && running.wants.mouse, "a program runs");
    read(&mut screen, b"last words");
    frames.end(&mut screen);
    let ended = frame_of(&frames, running.revision)?;
    assert!(ended.ended && !ended.text_waits, "nothing goes in any more");
    assert!(ended.wants == Wants::default(), "nobody wants the mouse");
    let words = &ended.changed[0].1.runs[0].text;
    assert!(words == "last words", "the last output is on the screen");
    Ok(())
}

#[test]
fn after_a_crash_the_last_whole_screen_stays() -> Result<(), String> {
    for (columns, rows) in [(20, 6), (10, 3), (20, 2)] {
        let mut screen = Screen::with_kitty_keyboard(20, 3, 0);
        let mut frames = Frames::new(20, 3);
        read(&mut screen, b"one\r\ntwenty letters stand");
        frames.take(&mut screen, true);
        let before = frame_of(&frames, 0)?;
        assert!(screen.resize(columns, rows).is_ok(), "a new size");
        let crash = b"\x1b[>1u".repeat(5000);
        assert!(screen.read(&crash).is_err(), "the emulator crashes");
        frames.end(&mut screen);
        let whole = frame_of(&frames, 0)?;
        assert!((whole.columns, whole.rows) == (20, 3), "the old size");
        assert!(whole.changed == before.changed, "the rows of that size");
        assert!(whole.ended && !whole.text_waits, "nobody listens");
    }
    Ok(())
}

#[test]
fn a_program_that_hides_its_cursor_still_says_where_text_goes() -> Result<(), String> {
    let mut screen = Screen::new(20, 4, 0);
    read(&mut screen, b"\x1b[?25l\x1b[2;5H");
    let mut frames = Frames::new(20, 4);
    frames.take(&mut screen, false);
    let frame = frame_of(&frames, 0)?;
    assert!(frame.cursor.is_none(), "the real cursor is hidden");
    assert!(
        frame.input == Cell { column: 4, row: 1 },
        "the text goes to the place of the cursor"
    );
    Ok(())
}

#[test]
fn the_rest_of_the_frame_is_sent_with_every_change() -> Result<(), String> {
    let mut screen = Screen::new(20, 4, 0);
    let mut frames = Frames::new(20, 4);
    frames.take(&mut screen, false);
    let first = frame_of(&frames, 0)?;
    frames.take(&mut screen, true);
    let waiting = frame_of(&frames, first.revision)?;
    assert!(waiting.text_waits, "the text waits");
    assert!(waiting.changed.is_empty(), "no row changed");
    read(&mut screen, b"\x1b[?2004h");
    frames.take(&mut screen, true);
    let marked = frame_of(&frames, waiting.revision)?;
    assert!(marked.wants.marked_paste, "the program wants marked pastes");
    read(&mut screen, b"\x1b[2;3H");
    frames.take(&mut screen, true);
    let moved = frame_of(&frames, marked.revision)?;
    assert!(
        moved.input == Cell { column: 2, row: 1 },
        "the cursor moved"
    );
    assert!(moved.changed.is_empty(), "no row changed");
    read(&mut screen, b"\x1b[?25l");
    frames.take(&mut screen, true);
    let hidden = frame_of(&frames, moved.revision)?;
    assert!(
        hidden.cursor.is_none(),
        "hiding the cursor alone is a change"
    );
    Ok(())
}
