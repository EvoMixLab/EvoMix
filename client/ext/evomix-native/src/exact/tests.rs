use super::PieceKind::{Blanks, Character, EmptyLines, Return, Space, Spaces, Tab, Tabs, Text};
use super::*;

fn command(text: &str) -> Exact {
    Exact::new(text, Role::Allowed, false)
}

/// The kind, the text and the count of each piece.
fn fields(pieces: &[Piece]) -> Vec<(PieceKind, &str, f64)> {
    let fields = |piece: &'_ Piece| (piece.kind, piece.count);
    let texts = pieces.iter().map(|piece| piece.text.as_str());
    let fields = pieces.iter().map(fields).zip(texts);
    fields
        .map(|((kind, count), text)| (kind, text, count))
        .collect()
}

fn text(text: &str) -> (PieceKind, &str, f64) {
    (Text, text, 1.0)
}

fn character(name: &str, count: f64) -> (PieceKind, &str, f64) {
    (Character, name, count)
}

fn room(kind: PieceKind, count: f64) -> (PieceKind, &'static str, f64) {
    (kind, "", count)
}

#[test]
fn what_nobody_could_see_has_a_mark() {
    let many = |blank: &str| blank.repeat(17);
    for (whole, pieces) in [
        ("npm test".to_owned(), vec![text("npm test")]),
        (
            "a\u{202e}b".to_owned(),
            vec![text("a"), character("U+202E", 1.0), text("b")],
        ),
        (
            "\u{200b}\u{200b}".to_owned(),
            vec![character("U+200B", 2.0)],
        ),
        (
            "a\n\n\n\n\nb".to_owned(),
            vec![text("a\n"), room(EmptyLines, 4.0), text("\nb")],
        ),
        (
            "\n \n\t\n\nb".to_owned(),
            vec![room(EmptyLines, 4.0), text("\nb")],
        ),
        (
            format!("a{}b", many(" ")),
            vec![text("a"), room(Spaces, 17.0), text("b")],
        ),
        (
            format!("{}b", many("\t")),
            vec![room(Tabs, 17.0), text("b")],
        ),
        (
            format!("a\nb{}\t", many(" ")),
            vec![text("a\nb"), room(Blanks, 18.0)],
        ),
    ] {
        let exact = command(&whole);

        assert_eq!(fields(&exact.pieces), pieces, "{whole:?}");
        assert_eq!(exact.original, Some(whole));
        let has_marks = pieces.iter().any(|(kind, ..)| *kind == Character);
        assert_eq!(exact.has_marks, has_marks, "{pieces:?}");
    }
}

#[test]
fn a_little_empty_room_stays() {
    let blanks = " ".repeat(16);
    let lines = ["a\n\n\n\nb", "a\n\n\n\n", "\n\n\n"];
    for whole in lines.into_iter().chain([&*format!("a{blanks}b"), &blanks]) {
        assert_eq!(fields(&command(whole).pieces), [text(whole)], "{whole:?}");
    }
    assert_eq!(command("").pieces, []);
}

#[test]
fn a_marked_character_ends_a_run() {
    let blanks = " ".repeat(10);
    // The lines beside the mark are not empty, because it stands in them.
    for room in [blanks.as_str(), "\n\n\n"] {
        let exact = command(&format!("{room}\u{200b}{room}"));

        let pieces = [text(room), character("U+200B", 1.0), text(room)];
        assert_eq!(fields(&exact.pieces), pieces);
    }
}

#[test]
fn a_name_has_one_line() {
    let exact = Exact::new("a\nb", Role::Name, false);

    let pieces = [text("a"), character("U+000A", 1.0), text("b")];
    assert_eq!(fields(&exact.pieces), pieces);
}

#[test]
fn what_is_typed_has_a_mark_for_each_key_that_leaves_nothing_to_see() {
    let many = " ".repeat(17);
    for (whole, pieces) in [
        (" a b ".to_owned(), vec![text(" a b"), room(Space, 1.0)]),
        ("y\n".to_owned(), vec![text("y"), room(Return, 1.0)]),
        ("\n".to_owned(), vec![room(Return, 1.0)]),
        (" ".to_owned(), vec![room(Space, 1.0)]),
        (
            "src/ma\t\t \n".to_owned(),
            vec![
                text("src/ma"),
                room(Tab, 2.0),
                room(Space, 1.0),
                room(Return, 1.0),
            ],
        ),
        (
            format!("a\n\n\n\n\nb{many}c{many}\n"),
            vec![
                text("a"),
                room(Return, 5.0),
                text("b"),
                room(Spaces, 17.0),
                text("c"),
                room(Space, 17.0),
                room(Return, 1.0),
            ],
        ),
        (
            "\u{3}\n".to_owned(),
            vec![character("U+0003", 1.0), room(Return, 1.0)],
        ),
    ] {
        let exact = Exact::new(&whole, Role::Typed, false);

        assert_eq!(fields(&exact.pieces), pieces, "{whole:?}");
        // Nobody hides something with such a key.
        assert_eq!(exact.has_marks, whole.contains('\u{3}'), "{whole:?}");
        assert_eq!(exact.original, Some(whole));
    }
}

#[test]
fn a_file_keeps_its_empty_room() {
    let whole = format!("a\n\n\n\n\n{}b", " ".repeat(40));
    let exact = Exact::new(&whole, Role::File, false);

    assert_eq!(fields(&exact.pieces), [text(&whole)]);
}

#[test]
fn only_what_a_person_allows_has_a_mark_in_a_word_that_needs_a_joiner() {
    // "I want" in Persian.
    let word = "می\u{200c}خواهم";

    for role in [Role::Words, Role::File] {
        let exact = Exact::new(word, role, false);
        assert_eq!(fields(&exact.pieces), [text(word)], "{role:?}");
    }
    for role in [Role::Allowed, Role::Name] {
        assert!(Exact::new(word, role, false).has_marks, "{role:?}");
    }
}

#[test]
fn what_an_agent_says_pushes_nothing_out_of_sight() {
    let exact = Exact::new("a\n\n\n\n\nb", Role::Words, false);

    let pieces = [text("a\n"), room(EmptyLines, 4.0), text("\nb")];
    assert_eq!(fields(&exact.pieces), pieces);
}

#[test]
fn a_line_break_at_the_end_begins_no_line() {
    for (whole, lines) in [("", 0.0), ("a", 1.0), ("a\n", 1.0), ("a\n\nb", 3.0)] {
        assert_eq!(command(whole).lines, lines, "{whole:?}");
    }
    let four = command("a\n\n\n\n\n");
    let pieces = [text("a\n"), room(EmptyLines, 4.0), text("\n")];
    assert_eq!(fields(&four.pieces), pieces);
    assert_eq!(four.lines, 5.0);
}

#[test]
fn only_a_text_that_is_too_long_has_a_gap() {
    let most = "é".repeat(MOST / 2);
    let exact = command(&most);
    assert_eq!((exact.missing, exact.original), (0.0, Some(most.clone())));

    let long = format!("a{most}");
    let cut = command(&long);
    let (start, end) = (&cut.pieces[0].text, &cut.end[0].text);
    assert!(long.starts_with(start.as_str()) && long.ends_with(end.as_str()));
    // A letter of two bytes is not cut in two.
    assert_eq!([start.len(), end.len()], [SHOWN - 1, SHOWN]);
    assert_eq!(cut.missing, (long.len() - start.len() - end.len()) as f64);
    assert_eq!(cut.original, None);

    let whole = Exact::new(&long, Role::Allowed, true);
    assert_eq!(fields(&whole.pieces), [text(&long)]);
    assert_eq!((whole.missing, whole.original), (0.0, Some(long)));
}

#[test]
fn marks_count_for_the_length() {
    // One mark stands for all of them, so there is nothing to cut.
    let empty = command(&"\n".repeat(1_000_000));
    assert_eq!(
        fields(&empty.pieces),
        [room(EmptyLines, 1_000_000.0), text("\n")]
    );

    // Each of these has a mark of its own, which takes more room than the character.
    let hidden = command(&"a\u{200b}".repeat(10_000));
    assert!(hidden.missing > 0.0 && hidden.has_marks);
    assert!(hidden.pieces.len() + hidden.end.len() < 2_000);
}

/// What made-up texts consist of.
const PARTS: [&str; 16] = [
    "a", "rm -rf", "é", "か", "ملف", "👍🏽", "\n", "\n", "\n", " ", " ", "\t", "\u{202e}",
    "\u{200b}", "\r", "\u{3000}",
];

fn is_blank(line: &str) -> bool {
    line.trim_matches([' ', '\t']).is_empty()
}

/// Gives numbers below a limit that look made up. The same seed gives the same ones.
fn made_up(seed: u64) -> impl FnMut(usize) -> usize {
    let mut state = seed;
    move |limit| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 32) as usize % limit
    }
}

#[test]
fn made_up_texts_come_back_from_their_parts() {
    for seed in 0..10_000 {
        let mut below = made_up(seed);
        let whole: String = (0..below(12))
            .map(|_| PARTS[below(PARTS.len())].repeat(1 + below(19)))
            .collect();

        let parts = parts(&whole, Role::Allowed);

        let sources: String = parts.iter().map(|part| part.source).collect();
        assert_eq!(sources, whole, "seed {seed}");
        for part in parts.iter().filter(|part| part.kind == Text) {
            let pieces = visible::pieces(part.source, Purpose::Allowing, Layout::SeveralLines);
            assert!(
                matches!(pieces[..], [visible::Piece::Seen(_)]),
                "seed {seed}"
            );
            let mut runs = part.source.split(|letter| letter != ' ' && letter != '\t');
            assert!(runs.all(|run| run.len() <= MOST_BLANKS), "seed {seed}");
            // The first and the last line can go on in a mark.
            let lines: Vec<&str> = part.source.split('\n').collect();
            let whole_lines = lines.get(1..lines.len() - 1).unwrap_or_default();
            let mut groups = whole_lines.windows(MOST_EMPTY_LINES + 1);
            let is_empty = |group: &[&str]| group.iter().all(|line| is_blank(line));
            assert!(!groups.any(is_empty), "seed {seed}");
        }
    }
}
