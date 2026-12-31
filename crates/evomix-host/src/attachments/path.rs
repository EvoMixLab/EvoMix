/// Whether every agent gets this path of a picture as it is, and nothing else because of it. It is
/// absolute and has no control characters.
pub(super) fn arrives(path: &str) -> bool {
    // Claude Code can take a first line like `/notes` or `/My Data/a.png` for a command.
    let is_command = |word: &str| word.rfind('/') == Some(0);
    let begins_like_a_command = path
        .split(char::is_whitespace)
        .next()
        .is_none_or(is_command);
    let signs: Vec<char> = path.chars().chain([' ']).collect();
    let mut near = signs.windows(3);
    !begins_like_a_command && near.all(|near| is_kept(near[0], near[1], near[2]))
}

/// Whether Claude Code leaves the character in the middle where it is and sees nothing else in it.
/// This was measured with 2.1.358.
fn is_kept(before: char, sign: char, after: char) -> bool {
    let is_symbol =
        |near: char| !(near.is_ascii() || near.is_alphanumeric() || near.is_whitespace());
    // The scripts from Arabic to Khmer need joiners in their words.
    let is_joined = |near: char| matches!(near, '\u{600}'..='\u{17ff}');
    match sign {
        '\\' => false,
        // It would read the file that is named behind it.
        '@' => !before.is_whitespace(),
        '\u{fe0f}' => is_symbol(before),
        '\u{200d}' if is_symbol(before) && is_symbol(after) => true,
        '\u{200b}'..='\u{200d}' => is_joined(before) && is_joined(after),
        _ => !is_invisible(sign),
    }
}

/// The characters that nobody sees, and those that change the line or the writing direction.
fn is_invisible(sign: char) -> bool {
    matches!(
        sign,
        '\u{ad}'
            | '\u{34f}'
            | '\u{61c}'
            | '\u{115f}'..='\u{1160}'
            | '\u{17b4}'..='\u{17b5}'
            | '\u{180b}'..='\u{180f}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{3164}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}'
            | '\u{ffa0}'
            | '\u{fff0}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e0fff}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_arrives_as_it_is_or_not() {
        for path in [
            "/Users/m/login.png",
            "/Users/m/logo@2x.png",
            "/x/node_modules/@types/a.png",
            "/x/a b.png",
            "/x/a(@b.png",
            // From the names of recordings.
            "/x/a\u{202f}b.png",
            "/x/Mu\u{308}ller.png",
            "/x/\u{6f22}\u{5b57}.png",
            // A joiner in a Persian word, and one in an emoji.
            "/x/\u{645}\u{6cc}\u{200c}\u{62e}.png",
            "/x/\u{1f469}\u{200d}\u{1f4bb}.png",
            "/x/\u{1f5c2}\u{fe0f} Projects/a.png",
            "/x/\u{2764}\u{fe0f}\u{200d}\u{1f525}.png",
        ] {
            assert!(arrives(path), "{path:?}");
        }
        for path in [
            // Claude Code reads the file behind the `@`.
            "/x/a @b.png",
            "/x/a\u{202f}@b.png",
            "/x/a\u{3000}\u{fe0f}@b.png",
            "/x/a\\b.png",
            "/x/a\u{ad}b.png",
            "/x/a\u{200b}b.png",
            "/x/1\u{200c}.png",
            "/x/\u{6f22}\u{200d}\u{5b57}.png",
            "/x/\u{1f469}\u{200d}.png",
            "/x/a\u{fe0f}.png",
            "/x/a\u{202e}gnp.exe.png",
            "/x/a\u{2028}b.png",
            "/x/a\u{e0041}.png",
            // Like a command.
            "/notes",
            "/My Data/a.png",
        ] {
            assert!(!arrives(path), "{path:?}");
        }
    }
}
