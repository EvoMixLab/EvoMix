//! Linked files in a prompt: the plain path that Claude Code reads, and the refusals for a link that would name another file.

use agent_client_protocol::v1::schema::ContentBlock;

use crate::acp::prompt_rules::{is_direction_mark, is_invisible};

/// Joins `text` blocks with newlines and appends `resource_link` file reference lines.
pub fn format_prompt_text(blocks: &[ContentBlock]) -> String {
    let parts: Vec<String> = blocks
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text(text) => Some(text.text.clone()),
            // Plain path, never `@path`, so Claude Code does not expand a Read of the file.
            ContentBlock::ResourceLink(link) => Some(resource_line(&link.uri)),
            _ => None,
        })
        .collect();
    parts.join("\n")
}

/// The line that names a linked resource: its plain path, or its address if the path would mention another file.
///
/// Claude Code reads the file behind an `@` that follows white space, and it asks nobody.
fn resource_line(uri: &str) -> String {
    let (path, is_file) = match parse_resource_uri(uri) {
        ResourceUri::Local(path) => (path, true),
        ResourceUri::Other(text) => (text, false),
        // prompt_refusal turns these two away before any prompt text is formatted.
        ResourceUri::Foreign(_) | ResourceUri::Unreadable => return uri.to_owned(),
    };
    if !has_mention(&path) {
        return path;
    }
    if is_file {
        let encoded = path.replace('%', "%25").replace('@', "%40");
        format!("{FILE_SCHEME}{encoded}")
    } else {
        path.replace('@', "%40")
    }
}

/// Whether an `@` stands at the start or right behind white space, or behind characters that Claude Code removes.
fn has_mention(text: &str) -> bool {
    let mut can_start = true;
    text.chars().any(|character| {
        let starts = can_start && character == '@';
        can_start = character.is_whitespace() || is_invisible(character);
        starts
    })
}

/// Whether a linked resource's path has a character that the driver takes out before the paste, which would change the file it names.
pub(crate) fn has_removed_path_character(blocks: &[ContentBlock]) -> bool {
    blocks.iter().any(|block| match block {
        ContentBlock::ResourceLink(link) => resource_path(&link.uri)
            .contains(|character: char| character.is_control() || is_direction_mark(character)),
        _ => false,
    })
}

/// Whether a linked resource names no file, because its path is empty; the line would vanish from the prompt.
pub(crate) fn has_empty_resource_path(blocks: &[ContentBlock]) -> bool {
    blocks.iter().any(|block| match block {
        ContentBlock::ResourceLink(link) => resource_path(&link.uri).is_empty(),
        _ => false,
    })
}

/// Whether a linked file's escapes do not decode to UTF-8, so its path has no text to name it with.
pub(crate) fn has_unreadable_resource_path(blocks: &[ContentBlock]) -> bool {
    blocks.iter().any(|block| match block {
        ContentBlock::ResourceLink(link) => {
            matches!(parse_resource_uri(&link.uri), ResourceUri::Unreadable)
        }
        _ => false,
    })
}

/// The address of the first linked resource that names another computer, if there is one.
pub(crate) fn foreign_resource_host(blocks: &[ContentBlock]) -> Option<String> {
    blocks.iter().find_map(|block| match block {
        ContentBlock::ResourceLink(link) => match parse_resource_uri(&link.uri) {
            ResourceUri::Foreign(host) => Some(host),
            _ => None,
        },
        _ => None,
    })
}

const FILE_SCHEME: &str = "file://";

/// What a `resource_link` names: a file on this computer, a file on another computer, or text.
enum ResourceUri {
    Local(String),
    /// A file on this computer whose escapes do not decode to UTF-8, so its path has no text.
    Unreadable,
    Foreign(String),
    Other(String),
}

/// Parses a file URI with any spelling of `file:` and an empty, `localhost` or loopback authority.
///
/// Query and fragment are dropped, because a literal `?` or `#` in a file URI is always percent-encoded.
fn parse_resource_uri(uri: &str) -> ResourceUri {
    let Some(scheme) = uri.get(..5) else {
        return ResourceUri::Other(uri.to_owned());
    };
    if !scheme.eq_ignore_ascii_case("file:") {
        return ResourceUri::Other(uri.to_owned());
    }
    let rest = &uri[5..];
    let (authority, path) = match rest.strip_prefix("//") {
        Some(after) => match after.find('/') {
            Some(slash) => (&after[..slash], &after[slash..]),
            None => (after, ""),
        },
        None => ("", rest),
    };
    if !authority.is_empty() && !is_local_authority(authority) {
        return ResourceUri::Foreign(authority.to_owned());
    }
    if !path.is_empty() && !path.starts_with('/') {
        return ResourceUri::Other(uri.to_owned());
    }
    let path_end = path.find(['?', '#']).unwrap_or(path.len());
    match percent_decode(&path[..path_end]) {
        Some(path) => ResourceUri::Local(path),
        None => ResourceUri::Unreadable,
    }
}

/// The authorities that name this computer: `localhost` and the loopback addresses.
fn is_local_authority(authority: &str) -> bool {
    authority.eq_ignore_ascii_case("localhost")
        || authority == "127.0.0.1"
        || authority.eq_ignore_ascii_case("[::1]")
}

/// Turns a `file://` URI into a plain path; other strings pass through unchanged.
fn resource_path(uri: &str) -> String {
    match parse_resource_uri(uri) {
        ResourceUri::Local(path) => path,
        ResourceUri::Other(text) | ResourceUri::Foreign(text) => text,
        ResourceUri::Unreadable => uri.to_owned(),
    }
}

/// Decodes `%XX` escapes as UTF-8; malformed escapes stay as written, and `None` when the result is not UTF-8.
fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match (bytes[index], bytes.get(index + 1), bytes.get(index + 2)) {
            (b'%', Some(&high), Some(&low)) => match (hex_value(high), hex_value(low)) {
                (Some(high), Some(low)) => {
                    decoded.push((high << 4) | low);
                    index += 3;
                }
                _ => {
                    decoded.push(bytes[index]);
                    index += 1;
                }
            },
            (byte, _, _) => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8(decoded).ok()
}

fn hex_value(digit: u8) -> Option<u8> {
    char::from(digit)
        .to_digit(16)
        .and_then(|value| u8::try_from(value).ok())
}
