//! A unified diff of two texts, with three lines around each change. The smallest difference is
//! searched for within a time budget. When the search runs out of time, the changed middle of the
//! texts is shown whole instead: longer, but still complete.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

/// Lines around each change.
const CONTEXT: usize = 3;
/// The largest table that the search fills in, in cells. A larger pair is shown whole.
const CELLS: usize = 4_000_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    Keep,
    Remove,
    Add,
}

/// A line of either text, with the number of old and new lines that come before it. The text keeps
/// its line end, if it has one.
struct Row<'a> {
    mark: Mark,
    text: &'a str,
    old_before: usize,
    new_before: usize,
}

pub(super) fn unified(old: &str, new: &str, budget: Duration) -> String {
    let old: Vec<&str> = old.split_inclusive('\n').collect();
    let new: Vec<&str> = new.split_inclusive('\n').collect();
    let marked = script(&old, &new, Instant::now() + budget);
    hunks(&numbered(&marked))
}

/// Every line of both texts, marked as kept, removed or added.
fn script<'a>(old: &[&'a str], new: &[&'a str], deadline: Instant) -> Vec<(Mark, &'a str)> {
    let prefix = old
        .iter()
        .zip(new)
        .take_while(|(before, after)| before == after)
        .count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(before, after)| before == after)
        .count();
    let old_middle = &old[prefix..old.len() - suffix];
    let new_middle = &new[prefix..new.len() - suffix];
    let middle =
        smallest(old_middle, new_middle, deadline).unwrap_or_else(|| whole(old_middle, new_middle));
    let mut marked: Vec<(Mark, &str)> = old[..prefix]
        .iter()
        .map(|line| (Mark::Keep, *line))
        .collect();
    marked.extend(middle);
    marked.extend(
        old[old.len() - suffix..]
            .iter()
            .map(|line| (Mark::Keep, *line)),
    );
    marked
}

/// The smallest difference, if the search finishes before the deadline and its table fits in
/// [`CELLS`]. The table holds the longest common part of every pair of suffixes.
fn smallest<'a>(
    old: &[&'a str],
    new: &[&'a str],
    deadline: Instant,
) -> Option<Vec<(Mark, &'a str)>> {
    let columns = new.len() + 1;
    if (old.len() + 1).checked_mul(columns)? > CELLS {
        return None;
    }
    let mut common = vec![0u32; (old.len() + 1) * columns];
    for old_at in (0..old.len()).rev() {
        if Instant::now() >= deadline {
            return None;
        }
        for new_at in (0..new.len()).rev() {
            common[old_at * columns + new_at] = if old[old_at] == new[new_at] {
                common[(old_at + 1) * columns + new_at + 1] + 1
            } else {
                common[(old_at + 1) * columns + new_at].max(common[old_at * columns + new_at + 1])
            };
        }
    }
    let (mut old_at, mut new_at) = (0, 0);
    let mut marked = Vec::new();
    while old_at < old.len() && new_at < new.len() {
        if old[old_at] == new[new_at] {
            marked.push((Mark::Keep, old[old_at]));
            old_at += 1;
            new_at += 1;
        } else if common[(old_at + 1) * columns + new_at] >= common[old_at * columns + new_at + 1] {
            marked.push((Mark::Remove, old[old_at]));
            old_at += 1;
        } else {
            marked.push((Mark::Add, new[new_at]));
            new_at += 1;
        }
    }
    marked.extend(old[old_at..].iter().map(|line| (Mark::Remove, *line)));
    marked.extend(new[new_at..].iter().map(|line| (Mark::Add, *line)));
    Some(marked)
}

/// The changed middle shown whole: every old line removed, then every new line added.
fn whole<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<(Mark, &'a str)> {
    old.iter()
        .map(|line| (Mark::Remove, *line))
        .chain(new.iter().map(|line| (Mark::Add, *line)))
        .collect()
}

fn numbered<'a>(marked: &[(Mark, &'a str)]) -> Vec<Row<'a>> {
    let (mut old, mut new) = (0, 0);
    marked
        .iter()
        .map(|&(mark, text)| {
            let row = Row {
                mark,
                text,
                old_before: old,
                new_before: new,
            };
            if mark != Mark::Add {
                old += 1;
            }
            if mark != Mark::Remove {
                new += 1;
            }
            row
        })
        .collect()
}

fn hunks(rows: &[Row]) -> String {
    let mut out = String::new();
    for (start, end) in ranges(rows) {
        push_hunk(&mut out, &rows[start..end]);
    }
    out
}

/// The rows of each hunk: every change with its context. Contexts that touch are joined.
fn ranges(rows: &[Row]) -> Vec<(usize, usize)> {
    let changed = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.mark != Mark::Keep)
        .map(|(index, _)| index);
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for index in changed {
        let start = index.saturating_sub(CONTEXT);
        let end = (index + CONTEXT + 1).min(rows.len());
        match ranges.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => ranges.push((start, end)),
        }
    }
    ranges
}

fn push_hunk(out: &mut String, rows: &[Row]) {
    let Some(first) = rows.first() else {
        return;
    };
    let old_count = rows.iter().filter(|row| row.mark != Mark::Add).count();
    let new_count = rows.iter().filter(|row| row.mark != Mark::Remove).count();
    // With no line of one text in the hunk, its start is the line before the hunk, as in a unified diff.
    let old_start = if old_count == 0 {
        first.old_before
    } else {
        first.old_before + 1
    };
    let new_start = if new_count == 0 {
        first.new_before
    } else {
        first.new_before + 1
    };
    let _ = writeln!(
        out,
        "@@ -{} +{} @@",
        range(old_start, old_count),
        range(new_start, new_count)
    );
    for row in rows {
        let sign = match row.mark {
            Mark::Keep => ' ',
            Mark::Remove => '-',
            Mark::Add => '+',
        };
        out.push(sign);
        out.push_str(row.text);
        // A text whose last line has no line end says so, as a unified diff does.
        if !row.text.ends_with('\n') {
            out.push_str("\n\\ No newline at end of file\n");
        }
    }
}

fn range(start: usize, count: usize) -> String {
    if count == 1 {
        start.to_string()
    } else {
        format!("{start},{count}")
    }
}
