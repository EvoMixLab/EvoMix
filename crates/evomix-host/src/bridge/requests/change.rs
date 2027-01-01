//! The difference that an edit of Claude Code makes, before anybody has looked into the file.

/// How many lines show around a change.
const AROUND: usize = 3;

/// Stands behind a line that ends with a line break, if the same line on the other side does not. Nothing
/// in a file can look like it, because every line of a file has a sign.
const WITH_BREAK: &str = "\\ ␊\n";

/// The difference between two pieces of a file. Nobody knows here where in the file they are, so no line
/// with `@@` says so.
pub fn replaced(old: &str, new: &str) -> String {
    let [old_lines, new_lines] =
        [old, new].map(|text| text.split_inclusive('\n').collect::<Vec<_>>());
    // Then the next line of the file moves up or down, even if the last lines look the same.
    let moves = !new.is_empty() && old.ends_with('\n') != new.ends_with('\n');
    let most = old_lines.len().min(new_lines.len());
    let most = most.saturating_sub(usize::from(moves));
    let is_same = |(old, new): &(&&str, &&str)| old == new;
    let pairs = old_lines.iter().zip(&new_lines);
    let before = pairs.take(most).take_while(is_same).count();
    let pairs = old_lines.iter().rev().zip(new_lines.iter().rev());
    let most = if moves { 0 } else { most - before };
    let after = pairs.take(most).take_while(is_same).count();

    let (old_end, new_end) = (old_lines.len() - after, new_lines.len() - after);
    let last = old_lines.len().min(old_end + AROUND);
    let mut difference = String::new();
    for (sign, lines) in [
        (' ', &old_lines[before.saturating_sub(AROUND)..before]),
        ('-', &old_lines[before..old_end]),
        ('+', &new_lines[before..new_end]),
        (' ', &old_lines[old_end..last]),
    ] {
        for line in lines {
            difference.push(sign);
            difference.push_str(line.strip_suffix('\n').unwrap_or(line));
            difference.push('\n');
        }
        let has_break = lines.last().is_some_and(|line| line.ends_with('\n'));
        if moves && sign != ' ' && has_break {
            difference.push_str(WITH_BREAK);
        }
    }
    difference
}
