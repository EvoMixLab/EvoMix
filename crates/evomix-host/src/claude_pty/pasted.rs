//! The wrapper that Claude Code puts around a large pasted text.

/// What Claude Code puts before the pasted text, up to the identifier.
const OPEN: &str = "\n\n<pasted_content id=\"";
/// What closes the opening tag after the identifier.
const TAG_END: &str = "\">\n";
/// What goes before the identifier in the closing tag.
const CLOSE: &str = "\n</pasted_content id=\"";
/// The length of the identifier: four hex digits.
const ID_LEN: usize = 4;

/// Takes off the wrapper that Claude Code puts around a large pasted text: the prompt starts with
/// two newlines and a `<pasted_content id="…">` tag, and ends with the matching closing tag.
/// Only the outermost wrapper is taken off; text that is not wrapped comes back as it is.
pub fn unwrap_pasted(text: &str) -> &str {
    let Some(rest) = text.strip_prefix(OPEN) else {
        return text;
    };
    let Some((id, rest)) = rest.split_at_checked(ID_LEN) else {
        return text;
    };
    if !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return text;
    }
    let Some(inner) = rest.strip_prefix(TAG_END) else {
        return text;
    };
    // Stripping from the end never cuts inside a character, unlike slicing by a byte length.
    let Some(inner) = inner.strip_suffix(TAG_END) else {
        return text;
    };
    let Some(inner) = inner.strip_suffix(id) else {
        return text;
    };
    let Some(body) = inner.strip_suffix(CLOSE) else {
        return text;
    };
    body
}
