//! The files that the screens hand over to the host, as paths on this computer.

use std::path::PathBuf;

/// The path of a file that the screens name: an absolute path, or a `file:` address whose bytes are
/// kept as they are. Anything else is not a file on this computer.
pub fn path_of(_file: &str) -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use std::os::unix::ffi::OsStrExt;

    use super::*;

    #[test]
    fn a_file_address_gives_its_path_with_the_bytes_kept() {
        let path = path_of("file:///data/a%20b%FF.png");

        assert_eq!(
            path.as_deref().map(|path| path.as_os_str().as_bytes()),
            Some(&b"/data/a b\xFF.png"[..])
        );
    }

    #[test]
    fn an_absolute_path_is_kept() {
        assert_eq!(path_of("/data/a.png"), Some(PathBuf::from("/data/a.png")));
    }

    #[test]
    fn a_relative_path_gives_none() {
        assert_eq!(path_of("a.png"), None);
    }

    #[test]
    fn a_web_address_gives_none() {
        assert_eq!(path_of("https://example.com/a.png"), None);
    }

    #[test]
    fn a_file_address_of_another_computer_gives_none() {
        assert_eq!(path_of("file://other.example/data/a.png"), None);
    }
}
