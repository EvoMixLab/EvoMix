use std::io;
use std::path::Path;

use icu_properties::props::{DefaultIgnorableCodePoint, GeneralCategory, GeneralCategoryGroup};
use icu_properties::{CodePointMapData, CodePointSetData};

use super::format::Format;

/// Every file system in use takes 255 bytes.
const LONGEST: usize = 200;

/// Names an attachment and the folder of its copy: 16 random bytes as hexadecimal digits.
pub(super) fn identifier() -> io::Result<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    Ok(format!("{:032x}", u128::from_ne_bytes(bytes)))
}

pub(super) fn is_identifier(name: &str) -> bool {
    name.len() == 32
        && name
            .bytes()
            .all(|digit| matches!(digit, b'0'..=b'9' | b'a'..=b'f'))
}

/// What people see of a name. A mark for the writing direction could hide its real ending.
pub(super) fn shown(name: &str) -> String {
    name.chars()
        .filter(|sign| {
            !sign.is_control()
                && !matches!(
                    sign,
                    '\u{61c}'
                        | '\u{200e}'..='\u{200f}'
                        | '\u{2028}'..='\u{202e}'
                        | '\u{2066}'..='\u{2069}'
                )
        })
        .collect()
}

/// The name of a copy, which every agent takes as it is.
pub(super) fn of_copy(name: &str, format: Option<Format>) -> String {
    let name: String = name.chars().map(harmless).collect();
    let name = trimmed(&name);
    let (stem, ending) = match format {
        Some(format) => with_ending_of(name, format),
        None => name
            .rsplit_once('.')
            .filter(|(_, ending)| is_ending(ending))
            .unwrap_or((name, "")),
    };
    let stem = trimmed(&stem[..stem.floor_char_boundary(LONGEST - ending.len() - 1)]);
    match (stem, ending) {
        ("", "") => "file".to_owned(),
        ("", _) => format!("picture.{ending}"),
        (_, "") => stem.to_owned(),
        _ => format!("{stem}.{ending}"),
    }
}

/// A path as text, if it has neither a line break nor another control character.
pub(super) fn plain(path: &Path) -> Option<&str> {
    path.to_str()
        .filter(|path| !path.chars().any(char::is_control))
}

fn harmless(sign: char) -> char {
    match sign {
        ' ' | '.' | '-' | '_' | '(' | ')' => sign,
        // Unicode calls some of them letters or accents, but nobody can see them.
        _ if CodePointSetData::new::<DefaultIgnorableCodePoint>().contains(sign) => '_',
        // macOS separates accents from their letters.
        _ if sign.is_alphanumeric() || is_accent(sign) => sign,
        _ => '_',
    }
}

fn is_accent(sign: char) -> bool {
    GeneralCategoryGroup::Mark.contains(CodePointMapData::<GeneralCategory>::new().get(sign))
}

/// Not everything behind a dot is one, such as the rest of a sentence.
fn is_ending(text: &str) -> bool {
    text.len() <= 20 && text.chars().all(char::is_alphanumeric)
}

/// Whether pictures that EvoMix knows have this ending.
fn is_of_a_picture(ending: &str) -> bool {
    let known = [
        "png", "jpg", "jpeg", "gif", "webp", "heic", "heif", "avif", "tif", "tiff",
    ];
    known.iter().any(|known| ending.eq_ignore_ascii_case(known))
}

/// Whether the ending of a name says that this is something else than a picture.
pub(super) fn says_no_picture(name: &str) -> bool {
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
    // Without a letter, it is the rest of a number, as in `Scan v1.2`.
    ending.contains(char::is_alphabetic) && is_ending(ending) && !is_of_a_picture(ending)
}

fn trimmed(name: &str) -> &str {
    name.trim_matches([' ', '.'])
}

/// The name without its ending, and the ending for what EvoMix keeps of the picture.
fn with_ending_of(name: &str, format: Format) -> (&str, &str) {
    let kept = format.ending();
    let Some((stem, ending)) = name.rsplit_once('.') else {
        return (name, kept);
    };
    match ending.to_ascii_lowercase().as_str() {
        fitting if fitting == kept => (stem, ending),
        "jpeg" if kept == "jpg" => (stem, ending),
        other if is_of_a_picture(other) => (stem, kept),
        _ => (name, kept),
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    use super::*;

    #[test]
    fn people_see_a_name_without_tricks() {
        for (name, seen) in [
            ("exe\u{202e}gpj.png", "exegpj.png"),
            ("a\nb.png", "ab.png"),
            ("a\u{1b}[31mb\u{2028}.png", "a[31mb.png"),
            ("👨\u{200d}👩\u{200d}👧.png", "👨\u{200d}👩\u{200d}👧.png"),
            ("نمی\u{200c}خواهم.pdf", "نمی\u{200c}خواهم.pdf"),
            ("cafe\u{301}.png", "cafe\u{301}.png"),
        ] {
            assert_eq!(shown(name), seen);
        }
    }

    #[test]
    fn a_copy_has_a_harmless_name() {
        for (name, format, copy) in [
            ("a\\b.png", Some(Format::Png), "a_b.png"),
            ("x @y.png", Some(Format::Png), "x _y.png"),
            ("a\u{202f}b.png", Some(Format::Png), "a_b.png"),
            (" .hidden.png ", Some(Format::Png), "hidden.png"),
            (
                "\u{7167}\u{7247} (1).png",
                Some(Format::Png),
                "\u{7167}\u{7247} (1).png",
            ),
            ("a/b.pdf", None, "a_b.pdf"),
            ("../../x", None, "_.._x"),
            (".hidden", None, "hidden"),
            ("a\u{3164}b\u{200b}.txt", None, "a_b_.txt"),
            // macOS writes an umlaut as two characters.
            ("Mu\u{308}ller.txt", None, "Mu\u{308}ller.txt"),
            ("नमस्ते.txt", None, "नमस्ते.txt"),
            ("ที่นี่.txt", None, "ที่นี่.txt"),
            ("a\u{34f}b\u{fe0f}.txt", None, "a_b_.txt"),
            ("", Some(Format::Png), "picture.png"),
            ("..", None, "file"),
        ] {
            assert_eq!(of_copy(name, format), copy, "{name:?}");
        }
    }

    #[test]
    fn the_ending_of_a_copy_says_what_it_is() {
        for (name, format, copy) in [
            ("IMG_0815.HEIC", Format::Heif, "IMG_0815.jpg"),
            ("scan.tif", Format::Tiff, "scan.png"),
            ("Pasted picture", Format::Png, "Pasted picture.png"),
            ("v1.2 draft", Format::Png, "v1.2 draft.png"),
            ("UPPER.PNG", Format::Png, "UPPER.PNG"),
            ("photo.jpeg", Format::Jpeg, "photo.jpeg"),
            ("a.png", Format::Jpeg, "a.jpg"),
            ("no ending.", Format::Gif, "no ending.gif"),
        ] {
            assert_eq!(of_copy(name, Some(format)), copy, "{name:?}");
        }
    }

    #[test]
    fn a_long_name_is_cut_before_its_ending() {
        for (ending, format) in [(".png", Some(Format::Png)), (".pdf", None)] {
            let copy = of_copy(&format!("{}{ending}", "ü".repeat(300)), format);

            assert!(copy.len() <= 200 && copy.len() > 190, "{}", copy.len());
            assert!(copy.ends_with(&format!("ü{ending}")), "{copy}");

            let copy = of_copy(&format!("{}{ending}", "a".repeat(300)), format);
            assert_eq!(copy.len(), 200);
        }
    }

    #[test]
    fn an_ending_can_say_that_it_is_no_picture() {
        for name in ["IMG_0815.DNG", "photo.nef", "photo.cr2", "scan.tiff.zip"] {
            assert!(says_no_picture(name), "{name}");
        }
        for name in [
            "scan.TIF",
            "scan.tiff",
            "photo.jpg",
            "Pasted picture",
            "v1.2 draft",
            "Scan v1.2",
            "scan.",
        ] {
            assert!(!says_no_picture(name), "{name}");
        }
    }

    #[test]
    fn only_a_plain_path_goes_to_an_agent() {
        for path in ["/a\nb", "/a\u{1b}b", "/a\tb", "/a\u{85}b"] {
            assert_eq!(plain(Path::new(path)), None, "{path:?}");
        }
        assert_eq!(plain(Path::new(OsStr::from_bytes(b"/a\xffb"))), None);
        // Claude Code gets the address of the first three, which is not decided here.
        for path in ["/a\u{202f}b", "/a\u{ad}b", "/a\u{2028}b", "/a 😀/b "] {
            assert_eq!(plain(Path::new(path)), Some(path));
        }
    }
}
