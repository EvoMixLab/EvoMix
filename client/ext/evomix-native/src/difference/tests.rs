use super::*;
use crate::exact::PieceKind;
use crate::problem::ProblemCode;

/// Reads a patch that must be readable. It fails the test when the patch cannot be read.
fn read_all(patch: &str, columns: usize) -> Vec<DifferenceRow> {
    match read(patch, columns) {
        Ok(rows) => rows,
        Err(problem) => panic!("the patch cannot be read: {problem:?}"),
    }
}

fn rows_of(patch: &str) -> Vec<DifferenceRow> {
    read_all(patch, 100_000)
}

fn text(row: &DifferenceRow) -> String {
    row.pieces.iter().map(|piece| piece.text.as_str()).collect()
}

#[test]
fn an_added_line_has_only_its_new_number() {
    let rows = rows_of("@@ -0,0 +1 @@\n+hello\n");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].kind, DifferenceRowKind::Added);
    assert_eq!((rows[0].old, rows[0].new), (None, Some(1.0)));
    assert_eq!(text(&rows[0]), "hello");
}

#[test]
fn a_removed_line_has_only_its_old_number() {
    let rows = rows_of("@@ -4 +3,0 @@\n-gone\n");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].kind, DifferenceRowKind::Removed);
    assert_eq!((rows[0].old, rows[0].new), (Some(4.0), None));
    assert_eq!(text(&rows[0]), "gone");
}

#[test]
fn a_context_line_has_both_numbers_and_each_side_counts_its_own_lines() {
    let rows = rows_of("@@ -3,2 +3,2 @@\n keep\n-old\n+new\n");
    let numbers: Vec<_> = rows
        .iter()
        .map(|row| (row.kind, row.old, row.new))
        .collect();
    assert_eq!(
        numbers,
        vec![
            (DifferenceRowKind::Unchanged, Some(3.0), Some(3.0)),
            (DifferenceRowKind::Removed, Some(4.0), None),
            (DifferenceRowKind::Added, None, Some(4.0)),
        ]
    );
}

#[test]
fn what_comes_before_the_first_hunk_is_not_a_row() {
    let patch =
        "diff --git a/f b/f\nindex 1111..2222 100644\n--- a/f\n+++ b/f\n@@ -1 +1 @@\n-a\n+b\n";
    let texts: Vec<String> = rows_of(patch).iter().map(text).collect();
    assert_eq!(texts, vec!["a", "b"]);
}

#[test]
fn unchanged_lines_between_two_hunks_are_one_gap_with_their_count() {
    let rows = rows_of("@@ -1,2 +1,2 @@\n a\n b\n@@ -10,2 +10,2 @@\n c\n d\n");
    let kinds: Vec<_> = rows.iter().map(|row| row.kind).collect();
    assert_eq!(
        kinds,
        vec![
            DifferenceRowKind::Unchanged,
            DifferenceRowKind::Unchanged,
            DifferenceRowKind::Gap,
            DifferenceRowKind::Unchanged,
            DifferenceRowKind::Unchanged,
        ]
    );
    assert_eq!(rows[2].count, 7.0);
    assert_eq!(rows[3].old, Some(10.0));
}

#[test]
fn a_line_without_a_line_break_at_its_end_is_followed_by_a_row() {
    let patch = "@@ -1 +1 @@\n-a\n\\ No newline at end of file\n+a\n\\ No newline at end of file\n";
    let kinds: Vec<_> = rows_of(patch).iter().map(|row| row.kind).collect();
    assert_eq!(
        kinds,
        vec![
            DifferenceRowKind::Removed,
            DifferenceRowKind::NoLineBreak,
            DifferenceRowKind::Added,
            DifferenceRowKind::NoLineBreak
        ]
    );
}

#[test]
fn a_long_line_breaks_and_only_its_first_row_has_numbers() {
    let patch = format!("@@ -0,0 +1 @@\n+{}\n", "a".repeat(25));
    let rows = read_all(&patch, 10);
    let widths: Vec<usize> = rows.iter().map(|row| text(row).len()).collect();
    assert_eq!(widths, vec![10, 10, 5]);
    let continued: Vec<bool> = rows.iter().map(|row| row.continued).collect();
    assert_eq!(continued, vec![false, true, true]);
    assert_eq!((rows[0].new, rows[1].new), (Some(1.0), None));
}

#[test]
fn a_mark_is_never_split_and_moves_to_the_next_row() {
    let rows = read_all("@@ -0,0 +1 @@\n+aaaaaaaaa\u{202e}b\n", 10);
    assert_eq!(rows.len(), 2);
    assert_eq!(text(&rows[0]), "aaaaaaaaa");
    let kinds: Vec<PieceKind> = rows[1].pieces.iter().map(|piece| piece.kind).collect();
    assert_eq!(kinds, vec![PieceKind::Character, PieceKind::Text]);
}

#[test]
fn a_hidden_character_is_a_mark_named_by_its_code_point() {
    let rows = rows_of("@@ -0,0 +1 @@\n+a\u{202e}b\n");
    let kinds: Vec<PieceKind> = rows[0].pieces.iter().map(|piece| piece.kind).collect();
    assert_eq!(
        kinds,
        vec![PieceKind::Text, PieceKind::Character, PieceKind::Text]
    );
    assert_eq!(rows[0].pieces[1].text, "U+202E");
}

#[test]
fn empty_lines_and_blanks_in_a_file_stay_as_they_are() {
    let patch = format!("@@ -0,0 +1,2 @@\n+\n+{}\n", " ".repeat(20));
    let rows = rows_of(&patch);
    assert_eq!(rows.len(), 2);
    assert!(rows[0].pieces.is_empty());
    assert_eq!(text(&rows[1]), " ".repeat(20));
    assert_eq!(rows[1].pieces.len(), 1);
}

#[test]
fn a_carriage_return_before_the_line_break_is_not_a_mark() {
    let rows = rows_of("@@ -1 +1 @@\n-abc\r\n+abd\r\n");
    assert_eq!(text(&rows[0]), "abc");
    assert!(
        rows.iter()
            .all(|row| row.pieces.iter().all(|piece| piece.kind == PieceKind::Text))
    );
}

/// The kind and the text of each piece of a row. A mark shows as its name, such as "U+000D".
fn shape(row: &DifferenceRow) -> Vec<(PieceKind, &str)> {
    row.pieces
        .iter()
        .map(|piece| (piece.kind, piece.text.as_str()))
        .collect()
}

#[test]
fn a_carriage_return_is_a_mark_when_another_line_of_the_patch_ends_in_a_line_feed_alone() {
    let rows = rows_of("@@ -1 +1 @@\n-abc\r\n+abd\n");
    assert_eq!(
        shape(&rows[0]),
        vec![(PieceKind::Text, "abc"), (PieceKind::Character, "U+000D")]
    );
    assert_eq!(shape(&rows[1]), vec![(PieceKind::Text, "abd")]);
}

#[test]
fn a_lone_carriage_return_makes_every_carriage_return_of_the_patch_a_mark() {
    let rows = rows_of("@@ -1 +1 @@\n-a\rb\r\n+c\r\n");
    assert_eq!(
        shape(&rows[0]),
        vec![
            (PieceKind::Text, "a"),
            (PieceKind::Character, "U+000D"),
            (PieceKind::Text, "b"),
            (PieceKind::Character, "U+000D"),
        ]
    );
    assert_eq!(
        shape(&rows[1]),
        vec![(PieceKind::Text, "c"), (PieceKind::Character, "U+000D")]
    );
}

#[test]
fn a_tab_takes_five_columns_with_the_blank_behind_it() {
    let rows = read_all("@@ -0,0 +1 @@\n+abcd\tx\n", 9);
    assert_eq!(rows.len(), 2);
    assert_eq!(text(&rows[0]), "abcd\t");
    assert_eq!(text(&rows[1]), "x");
}

#[test]
fn a_hunk_header_that_cannot_be_read_is_an_error_and_not_silence() {
    let problem = read("@@ -x +1 @@\n+a\n", 100_000).err();
    assert_eq!(
        problem.map(|problem| problem.code),
        Some(ProblemCode::Difference)
    );
}

#[test]
fn a_combined_hunk_header_of_a_merge_is_an_error() {
    let problem = read("@@@ -1 -1 +1 @@@\n a\n", 100_000).err();
    assert_eq!(
        problem.map(|problem| problem.code),
        Some(ProblemCode::Difference)
    );
}

#[tokio::test]
async fn a_hunk_header_that_cannot_be_read_comes_back_as_a_problem_with_no_rows() {
    let answer = Difference::rows("@@ -x +1 @@\n+a\n".to_owned(), 100_000.0).await;
    assert!(answer.rows.is_empty());
    assert_eq!(
        answer.problem.map(|problem| problem.code),
        Some(ProblemCode::Difference)
    );
}

#[test]
fn a_line_outside_the_counts_of_its_hunk_is_an_error_and_not_silence() {
    for patch in [
        "@@ -1 +1 @@\n-a\n+b\n+c\n",
        "@@ -1 +1 @@\n a\n-b\n",
        "@@ -1 +1 @@\n-a\n+b\ndiff --git a/g b/g\n",
    ] {
        let problem = read(patch, 100_000).err();
        assert_eq!(
            problem.map(|problem| problem.code),
            Some(ProblemCode::Difference),
            "{patch}"
        );
    }
}

#[test]
fn a_hunk_that_ends_before_its_counts_are_full_is_an_error_and_not_silence() {
    for patch in [
        "@@ -1,3 +1,3 @@\n a\n",
        "@@ -1,3 +1,3 @@\n a\n@@ -10 +10 @@\n-x\n",
    ] {
        let problem = read(patch, 100_000).err();
        assert_eq!(
            problem.map(|problem| problem.code),
            Some(ProblemCode::Difference),
            "{patch}"
        );
    }
}

#[test]
fn a_joiner_or_a_wide_blank_that_reading_keeps_brings_no_mark_in_a_difference() {
    for line in [
        "می\u{200c}خواهم",
        "क्\u{200d}ष",
        "ක්\u{200d}ය",
        "\u{5909}\u{3000}x",
        "변수\u{3000}x",
        "ｱ\u{3000}x",
        "ハ\u{309a}\u{3000}x",
    ] {
        let rows = rows_of(&format!("@@ -0,0 +1 @@\n+{line}\n"));
        assert_eq!(rows.len(), 1, "{line}");
        assert_eq!(text(&rows[0]), line);
        assert!(
            rows[0]
                .pieces
                .iter()
                .all(|piece| piece.kind == PieceKind::Text),
            "{line}"
        );
    }
}

#[test]
fn a_line_of_more_than_2000_characters_is_cut_and_says_how_many_are_missing() {
    let patch = format!("@@ -0,0 +1 @@\n+{}\n", "a".repeat(2_005));
    let rows = rows_of(&patch);
    assert_eq!(rows.len(), 2);
    assert_eq!(text(&rows[0]).chars().count(), 2_000);
    assert_eq!(rows[1].kind, DifferenceRowKind::Cut);
    assert_eq!(rows[1].count, 5.0);
}

const TEXTS: [&str; 9] = [
    "",
    " ",
    "a",
    "é",
    "ü x",
    "🙂",
    " \tb",
    "-dash",
    "@@ -1 +1 @@",
];

/// Kind, old number, new number, text and count, as a row must show them.
type Expected = (DifferenceRowKind, Option<f64>, Option<f64>, String, f64);

/// A made-up patch of one to three hunks, with the rows that it must give back.
fn made_up_patch(rng: &mut fastrand::Rng) -> (String, Vec<Expected>) {
    let mut patch = String::new();
    let mut expected = Vec::new();
    let (mut old, mut new) = (1_usize, 1_usize);
    for index in 0..=rng.usize(0..3) {
        let gap = if index == 0 {
            rng.usize(0..4)
        } else {
            rng.usize(0..6)
        };
        old += gap;
        new += gap;
        if index > 0 && gap > 0 {
            expected.push((
                DifferenceRowKind::Gap,
                None,
                None,
                String::new(),
                gap as f64,
            ));
        }
        let (first_old, first_new) = (old, new);
        let (mut old_count, mut new_count) = (0_usize, 0_usize);
        let mut body = String::new();
        for _ in 0..=rng.usize(0..6) {
            let text = TEXTS[rng.usize(0..TEXTS.len())];
            let (kind, sign) = match rng.usize(0..3) {
                0 => (DifferenceRowKind::Unchanged, ' '),
                1 => (DifferenceRowKind::Removed, '-'),
                _ => (DifferenceRowKind::Added, '+'),
            };
            body.push_str(&format!("{sign}{text}\n"));
            let (old_number, new_number) = match kind {
                DifferenceRowKind::Added => (None, Some(new)),
                DifferenceRowKind::Removed => (Some(old), None),
                _ => (Some(old), Some(new)),
            };
            expected.push((
                kind,
                old_number.map(|number| number as f64),
                new_number.map(|number| number as f64),
                text.to_owned(),
                0.0,
            ));
            if kind != DifferenceRowKind::Added {
                old += 1;
                old_count += 1;
            }
            if kind != DifferenceRowKind::Removed {
                new += 1;
                new_count += 1;
            }
        }
        let old_start = if old_count == 0 {
            first_old - 1
        } else {
            first_old
        };
        let new_start = if new_count == 0 {
            first_new - 1
        } else {
            first_new
        };
        patch.push_str(&format!(
            "@@ -{old_start},{old_count} +{new_start},{new_count} @@\n{body}"
        ));
    }
    (patch, expected)
}

#[test]
fn a_thousand_made_up_patches_give_back_every_line_with_its_sign_and_number() {
    let mut rng = fastrand::Rng::with_seed(15);
    for case in 0..1_000 {
        let (patch, expected) = made_up_patch(&mut rng);
        let got: Vec<Expected> = rows_of(&patch)
            .iter()
            .map(|row| (row.kind, row.old, row.new, text(row), row.count))
            .collect();
        assert_eq!(got, expected, "case {case}:\n{patch}");
    }
}
