use alacritty_terminal::event::VoidListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::vte::ansi::Processor;
use fastrand::Rng;

use super::*;
use crate::terminal::{BlockedBy, ReportedState};

const REPORTS: &str =
    "\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\";

fn passed(output: &[u8]) -> Vec<u8> {
    Filter::default().read(output).output
}

/// What a parser finds in some output.
#[derive(Default, PartialEq)]
struct Found {
    effects: String,
    commands: Vec<Vec<u8>>,
}

impl Found {
    fn of(output: &[u8]) -> Self {
        let mut found = Self::default();
        Parser::new().advance(&mut found, output);
        found
    }
}

/// Leaves out what has no effect: the ends of strings, canceled sequences, `DEL` and the control
/// characters from 0x80 on.
impl Perform for Found {
    fn print(&mut self, letter: char) {
        if letter != '\x7f' {
            self.effects.push(letter);
        }
    }

    fn execute(&mut self, byte: u8) {
        if ![CAN, SUB].contains(&byte) && byte < 0x80 {
            self.effects += &format!("<{byte}>");
        }
    }

    fn csi_dispatch(&mut self, params: &Params, between: &[u8], ignore: bool, action: char) {
        if !ignore {
            self.effects += &format!("<{params:?} {between:?} {action}>");
        }
    }

    fn esc_dispatch(&mut self, between: &[u8], ignore: bool, byte: u8) {
        if byte != b'\\' && !ignore {
            self.effects += &format!("<{between:?} {byte}>");
        }
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], _bell_terminated: bool) {
        self.commands.push(params.join(&b';'));
    }
}

#[test]
fn what_passes_has_the_expected_effect() {
    let kept: &[u8] = b"\x1b[>4;1m\x1b[<u\x1b[=5u\x1b[2 q\x1b[!p";
    let cases: [(&[u8], &[u8]); 28] = [
        (kept, kept),
        (b"\x1b]0;a;b\x07ok", b"\x1b]0;a;b\x07ok"),
        (b"\x1b]2;a\x1b\\ok", b"\x1b]2;a\x07ok"),
        (b"\x1b]0;a\x1b[31mok", b"\x1b]0;a\x07\x1b[31mok"),
        (b"\x1b]\r0;a\nb\x07ok", b"\x1b]0;ab\x07ok"),
        (b"\x1b]10;?\x07ok", b"\x1b]10;?\x07ok"),
        (b"\x1b]10;#ffffff\x07ok", b"ok"),
        (b"\x1b]52;c;aGk=\x07ok", b"ok"),
        (b"\x1b]7501;state=idle\x07ok", b"ok"),
        // Only a command ends with a bell.
        (b"\x1bPqa\x07b\x1b\\ok", b"ok"),
        (b"\x1bXa\x07b\x18ok", b"ok"),
        (b"\x1b^a\x07b\x1a]ok", b"]ok"),
        (b"\x1b_Ga\x07b\x1b\\ok", b"ok"),
        // The escape of a string that is dropped ends what came before it.
        (b"\x1b]0;a\x1b]9;b\x07ok", b"\x1b]0;a\x07ok"),
        (b"\x1b[1\x1b]9;b\x07mok", b"mok"),
        // What a parser skips after an escape hides no string.
        (b"\x1b\0]9;b\x07ok", b"\0ok"),
        (b"\x1b\x7f\xff\x1b\r]9;b\x07ok", b"\rok"),
        // A letter keeps 16 marks. They have to stand behind it, or they could pile up on any cell.
        (&marks("e", 17), &marks("e", 16)),
        (&marks("e\x1b[0m\x1b[K", 1), &marks("e\x1b[0m\x1b[K", 1)),
        (&marks("e\x1b[C\x1b[D", 1), b"e\x1b[C\x1b[D"),
        (&marks("e\r", 1), b"e\r"),
        // Without wrapping, a wide letter that does not fit is not written.
        (
            &marks("\x1b[?25;7l\u{4e16}", 1),
            "\x1b[?25;7l\u{4e16}".as_bytes(),
        ),
        (
            &marks("\x1b[?7l\x1bc\u{4e16}", 1),
            &marks("\x1b[?7l\x1bc\u{4e16}", 1),
        ),
        // Only a letter is repeated, and not 65,535 times.
        (b"a\x1b[bb\x1b[5b", b"a\x1b[1bb\x1b[5b"),
        (b"a\x1b[C\x1b[65535;1b", b"a\x1b[C\x1b[1000b"),
        (
            "e\u{301}\x1b[5b\x1b[C\x1b[5b".as_bytes(),
            "e\u{301}\x1b[C".as_bytes(),
        ),
        // No row has more than 1,000 tab stops to go back to.
        (b"\x1b[Z\x1b[5Z\x1b[65535Z", b"\x1b[1Z\x1b[5Z\x1b[1000Z"),
        (&marks("e\x1b[Z", 1), b"e\x1b[1Z"),
    ];
    for (output, expected) in cases {
        assert!(
            Found::of(&passed(output)) == Found::of(expected),
            "{}",
            output.escape_ascii()
        );
    }
}

fn marks(before: &str, count: usize) -> Vec<u8> {
    format!("{before}{}", "\u{301}".repeat(count)).into_bytes()
}

#[test]
fn everything_else_passes_unchanged() {
    let half = "t".repeat(700);
    let parts = b"\x1b|\x1b[|\x1b]0;|\x1b]9;|\x1b\\|\x07|\x18|\0|\x7f|\xff|\x9d|\xc2|\xe4\xb8\x96|]|0;|38:2::7|\
        P|_|\\|?|$|(|m";
    let parts = parts.split(|&byte| byte == b'|');
    let parts: Vec<&[u8]> = parts.chain([half.as_bytes()]).collect();
    let mut rng = Rng::with_seed(60);
    let mut titles = 0;
    for history in 0..20_000 {
        let pieces: Vec<&[u8]> = (0..12).map(|_| parts[rng.usize(..parts.len())]).collect();
        let mut filter = Filter::default();
        let read = |piece: &&[u8]| filter.read(piece).output;
        let (mut before, after) = (
            Found::of(&pieces.concat()),
            Found::of(&pieces.iter().flat_map(read).collect::<Vec<u8>>()),
        );
        assert!(before.effects == after.effects, "history {history}");
        let fits = |command: &Vec<u8>| command.starts_with(b"0;") && command.len() <= 1026;
        before.commands.retain(fits);
        assert!(before.commands == after.commands, "history {history}");
        titles += after.commands.len();
    }
    assert!(titles > 1000, "only {titles} titles have passed");
}

struct Size;

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        4
    }

    fn screen_lines(&self) -> usize {
        4
    }

    fn columns(&self) -> usize {
        6
    }
}

#[test]
fn no_output_puts_more_than_16_marks_on_a_cell() {
    let many = "\u{301}".repeat(12);
    let (narrow, wide) = (format!("a{many}"), format!("\u{4e16}{many}"));
    let parts = "\x7f|\r|\n|\x08|\t|\x1b[C|\x1b[D|\x1b[H|\x1b[6G|\x1b[9b|\x1b[K|\x1b[1K|\x1b[m|\x1b[P|\x1b[@|\
        \x1b7|\x1b8|\x1b[?7l|\x1b[?7h|\x1bc|\x1b[4h|\x1b[?1049h|\x1b[?1049l|\x1b[?2026h|\x1b[?2026l|\
        \x1b]8;;a\x07";
    let parts: Vec<&str> = parts
        .split('|')
        .chain(["a", &many, &narrow, &wide])
        .collect();
    let mut rng = Rng::with_seed(60);
    let mut most = 0;
    for history in 0..5_000 {
        let mut filter = Filter::default();
        let mut term = Term::new(Config::default(), &Size, VoidListener);
        let mut parser: Processor = Processor::new();
        for _ in 0..60 {
            let part = parts[rng.usize(..parts.len())];
            parser.advance(&mut term, &filter.read(part.as_bytes()).output);
            for cell in term.grid().display_iter() {
                most = most.max(cell.zerowidth().map_or(0, <[char]>::len));
            }
            assert!(most <= 16, "{most} marks in history {history}");
        }
    }
    assert!(most == 16, "at most {most} marks have passed");
}

#[test]
fn long_text_is_dropped() {
    let title = |count: usize| format!("\x1b]0;{}\x07", "a".repeat(count)).into_bytes();
    assert!(passed(&title(1024)) == title(1024));
    assert!(passed(&title(1025)).is_empty());

    // Instead of a link that is too long, the link before it ends.
    let end = b"\x1b]8;;\x07";
    let link = |count: usize| format!("\x1b]8;;{}\x07", "\u{e9}".repeat(count)).into_bytes();
    assert!(passed(&link(2048)) == link(2048));
    assert!(passed(&link(2049)) == end);
    assert!(passed(&link(20_000)) == end);
    let with_id = |count: usize| format!("\x1b]8;{};a\x07", "i".repeat(count)).into_bytes();
    assert!(passed(&with_id(256)) == with_id(256));
    assert!(passed(&with_id(257)) == end);
}

#[test]
fn a_command_that_was_cut_never_passes() {
    let end = b"\x1b]8;;\x07";
    let link = |rest: &str| format!("\x1b]8;{rest}\x07").into_bytes();
    // The parser gets 8 KiB of it, and keeps what stands before the 16th semicolon.
    let cut = [
        "p".repeat(9000) + ";https://a.example",
        "p;".to_owned() + &"\u{1f44b}".repeat(2049),
        ";https://a.example/".to_owned() + &";x".repeat(20),
    ];
    for rest in cut {
        assert!(passed(&link(&rest)) == end, "{} bytes", rest.len());
    }
    let whole = link(&(";https://a.example/".to_owned() + &";x".repeat(12)));
    assert!(passed(&whole) == whole);
    let title = |parts: usize| format!("\x1b]0;a{}\x07", ";x".repeat(parts)).into_bytes();
    assert!(passed(&title(20)).is_empty());
    assert!(passed(&title(13)) == title(13));
    // For the emulator, this is no link.
    assert!(passed(b"\x1b]8;x\x07").is_empty());
    // The parser leaves control characters out, so they are not a part of its 8 KiB.
    let ends = [BEL, CAN, SUB, ESC];
    let left_out = (0..0x20).filter(|byte| !ends.contains(byte));
    let left_out: String = left_out.map(char::from).collect();
    let with = |inside: &str| link(&format!(";https://a.example/{inside}{}", "x".repeat(1000)));
    assert!(passed(&with(&left_out.repeat(300))) == with(""));
    // The beginning of a state can be another state.
    let report = format!("\x1b]7501;{}:state=idlezz\x07", "a".repeat(8176));
    assert!(Filter::default().read(report.as_bytes()).reports.is_empty());
}

#[test]
fn the_name_of_the_terminal_is_answered_in_both_forms() {
    let name = concat!("\x1bP>|EvoMix ", env!("CARGO_PKG_VERSION"), "\x1b\\");
    for query in [b"\x1b[>0q".as_slice(), b"\x1b[>q".as_slice()] {
        assert!(Filter::default().read(query).answers == name.as_bytes());
    }
}

#[test]
fn the_question_about_reports_is_answered_in_both_forms() {
    for query in [
        b"\x1b]7501;?\x07".as_slice(),
        b"\x1b]7501;?\x1b\\".as_slice(),
    ] {
        let passed = Filter::default().read(query);
        assert!(passed.answers == REPORTS.as_bytes());
        assert!(passed.was_asked, "somebody wants to know");
    }
}

#[test]
fn the_question_about_reports_gets_no_answer_after_idle() {
    let mut filter = Filter::default();
    let passed = filter.read(b"\x1b]7501;state=idle:app=claude-code\x07");
    assert_eq!(passed.reports, [ReportedState::Idle]);
    assert!(!passed.was_asked, "a report is no question");
    assert!(filter.read(b"\x1b]7501;?\x07").answers.is_empty());
}

#[test]
fn reports_are_read_until_the_end() {
    let cases: [(&str, Option<ReportedState>); 9] = [
        (
            "\x1b]7501;state=idle:app=claude-code\x07",
            Some(ReportedState::Idle),
        ),
        (
            "\x1b]7501;app=claude-code:state=working\x07",
            Some(ReportedState::Working),
        ),
        (
            "\x1b]7501;state=blocked:kind=permission\x07",
            Some(ReportedState::Blocked(Some(BlockedBy::Permission))),
        ),
        (
            "\x1b]7501;state=blocked:kind=question\x07",
            Some(ReportedState::Blocked(Some(BlockedBy::Question))),
        ),
        (
            "\x1b]7501;state=blocked:kind=auth\x07",
            Some(ReportedState::Blocked(Some(BlockedBy::SignIn))),
        ),
        (
            "\x1b]7501;state=blocked:kind=new\x07",
            Some(ReportedState::Blocked(None)),
        ),
        ("\x1b]7501;state=done\x07", Some(ReportedState::Done)),
        ("\x1b]7501;state=error\x07", Some(ReportedState::Error)),
        ("\x1b]7501;state=new\x07", None),
    ];
    for (index, (input, expected)) in cases.into_iter().enumerate() {
        let reports = Filter::default().read(input.as_bytes()).reports;
        assert!(
            reports == expected.into_iter().collect::<Vec<_>>(),
            "case {index}"
        );
    }
}

#[test]
fn a_marked_screen_that_ends_is_seen_once() {
    let mut filter = Filter::default();
    assert!(!filter.read(b"\x1b[?2026habc").finished_one);
    assert!(filter.read(b"\x1b[?2026l").finished_one);
    assert!(!filter.read(b"\x1b[?2026:1l\x1b[?2026;7lx").finished_one);
}
