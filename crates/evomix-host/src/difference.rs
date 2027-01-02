//! Differences that an adapter writes itself, for a person who decides about a change.

/// The difference between nothing and this text, or the other way round.
pub fn whole(text: &str, sign: char) -> String {
    if text.is_empty() {
        return String::new();
    }
    let lines = match text.split_inclusive('\n').count() {
        1 => "1".to_owned(),
        count => format!("1,{count}"),
    };
    let mut difference = match sign {
        '+' => format!("@@ -0,0 +{lines} @@\n"),
        _ => format!("@@ -{lines} +0,0 @@\n"),
    };
    for line in text.split_inclusive('\n') {
        difference.push(sign);
        difference.push_str(line);
    }
    if !text.ends_with('\n') {
        difference.push_str("\n\\ No newline at end of file\n");
    }
    difference
}

/// The same lines without the one that says where in the file they are.
pub fn without_place(difference: &str) -> &str {
    match difference.split_once('\n') {
        Some((place, lines)) if place.starts_with("@@") => lines,
        _ => difference,
    }
}
