//! The wrapper that Claude Code puts around a large pasted text.

/// What opens the wrapper, up to the identifier.
const OPEN: &str = "<pasted_content id=\"";
/// What closes the opening tag after the identifier.
const TAG_END: &str = "\">\n";
/// What goes before the identifier in the closing tag.
const CLOSE: &str = "\n</pasted_content id=\"";
/// Takes off each `<pasted_content id="xxxx">` wrapper Claude Code puts around a large pasted
/// text wherever it stands, for `session/load` replay only: a live prompt is matched against
/// the text that was sent, which can hold such tags itself. The newline after an opening tag
/// and the one before its closing tag belong to the wrapper and always go; the newlines outside
/// it go only where nothing else stands on that side.
pub fn unwrap_pasted(text: &str) -> String {
    // A text without any closing tag holds no complete wrapper; returning here saves a scan of the
    // rest for each opening tag it holds.
    if !text.contains(CLOSE) {
        return text.to_owned();
    }
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(OPEN) {
        let (before, tag) = rest.split_at(start);
        let Some((id, after_open, tag_len)) = open_tag(tag) else {
            result.push_str(before);
            result.push_str(OPEN);
            rest = &tag[OPEN.len()..];
            continue;
        };
        let close = format!("{CLOSE}{id}\">");
        let open = format!("{OPEN}{id}{TAG_END}");
        // A wrapper is closed by the last tag of its id before the next wrapper of that id opens,
        // or by the last close of its id when none stands before: a pasted text may hold a close
        // tag of its own, but wrappers never nest.
        let before_next = after_open
            .find(&open)
            .map_or(after_open, |next| &after_open[..next]);
        let Some(end) = before_next
            .rfind(&close)
            .or_else(|| after_open.rfind(&close))
        else {
            result.push_str(before);
            result.push_str(&tag[..tag_len]);
            rest = &tag[tag_len..];
            continue;
        };
        result.push_str(without_wrapper_newlines(before));
        result.push_str(&after_open[..end]);
        rest = without_trailing_newline(&after_open[end + close.len()..]);
    }
    result.push_str(rest);
    result
}

/// The identifier, what follows a complete opening tag at the start of `tag`, and the tag's length.
fn open_tag(tag: &str) -> Option<(&str, &str, usize)> {
    let rest = tag.strip_prefix(OPEN)?;
    let end = rest.find('"')?;
    let id = &rest[..end];
    if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let after = rest[end..].strip_prefix(TAG_END)?;
    Some((id, after, OPEN.len() + end + TAG_END.len()))
}

/// What stands before a wrapper: the newlines that open it are dropped when nothing precedes it.
fn without_wrapper_newlines(before: &str) -> &str {
    if before == "\n\n" { "" } else { before }
}

/// What stands after a wrapper: its last newline is dropped when nothing follows it.
fn without_trailing_newline(after: &str) -> &str {
    if after == "\n" { "" } else { after }
}
