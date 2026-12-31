use imagesize::{Compression, ImageType, blob_size, image_type};

use super::AttachError;

/// How many bytes tell what a file is.
pub(super) const BEGINNING: u64 = 64;

/// A small file can unpack to many gigabytes. This many pixels take 480 MB.
const MOST_PIXELS: usize = 120_000_000;

/// A picture that EvoMix can show, by its content and not by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Format {
    Png,
    Jpeg,
    Gif,
    Webp,
    Heif,
    Avif,
    Tiff,
}

impl Format {
    /// Which picture begins with these bytes, if it is one.
    pub fn of(beginning: &[u8]) -> Option<Self> {
        Some(match image_type(beginning).ok()? {
            ImageType::Png => Self::Png,
            ImageType::Jpeg => Self::Jpeg,
            // The library looks at the first four letters only, and a text can begin with them.
            ImageType::Gif if is_gif(beginning) => Self::Gif,
            ImageType::Webp => Self::Webp,
            ImageType::Tiff => Self::Tiff,
            // The library calls videos a HEIF, too, but does not know their compression.
            ImageType::Heif(Compression::Hevc | Compression::Jpeg) => Self::Heif,
            ImageType::Heif(Compression::Av1) => Self::Avif,
            _ => return None,
        })
    }

    /// What `sips` has to make of it, because no agent takes it as it is.
    pub fn converted_to(self) -> Option<&'static str> {
        match self {
            Self::Heif => Some("jpeg"),
            Self::Avif | Self::Tiff => Some("png"),
            Self::Png | Self::Jpeg | Self::Gif | Self::Webp => None,
        }
    }

    /// The ending of what EvoMix keeps of it.
    pub fn ending(self) -> &'static str {
        match self {
            Self::Jpeg | Self::Heif => "jpg",
            Self::Png | Self::Avif | Self::Tiff => "png",
            Self::Gif => "gif",
            Self::Webp => "webp",
        }
    }
}

fn is_gif(beginning: &[u8]) -> bool {
    beginning.starts_with(b"GIF87a") || beginning.starts_with(b"GIF89a")
}

/// The longer side of a picture that is neither damaged nor too large.
pub(super) fn longer_side(picture: &[u8]) -> Result<usize, AttachError> {
    let size = blob_size(picture).map_err(|_| AttachError::Damaged)?;
    match size.width.saturating_mul(size.height) {
        0 => Err(AttachError::Damaged),
        1..=MOST_PIXELS => Ok(size.width.max(size.height)),
        _ => Err(AttachError::LargePicture),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The beginning of a PNG of this size.
    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut picture = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        picture.extend(width.to_be_bytes());
        picture.extend(height.to_be_bytes());
        picture
    }

    #[test]
    fn a_picture_is_known_by_its_content() {
        for (beginning, format) in [
            (png(1, 1).as_slice(), Format::Png),
            (b"\xff\xd8\xff\xe0\0\x10JFIF\0\x01", Format::Jpeg),
            (b"GIF87a\x01\0\x01\0\0\0", Format::Gif),
            (b"GIF89a\x01\0\x01\0\0\0", Format::Gif),
            (b"RIFF\x1a\0\0\0WEBPVP8L", Format::Webp),
            (b"\0\0\0\x24ftypheic\0\0\0\0mif1MiPr", Format::Heif),
            (b"\0\0\0\x18ftypmif1\0\0\0\0heicmif1", Format::Heif),
            (b"\0\0\0\x20ftypavif\0\0\0\0avifmif1", Format::Avif),
            (b"II\x2a\0\x08\0\0\0\0\0\0\0", Format::Tiff),
            (b"MM\0\x2a\0\0\0\x08\0\0\0\0", Format::Tiff),
        ] {
            assert_eq!(Format::of(beginning), Some(format), "{beginning:?}");
        }
    }

    #[test]
    fn other_content_is_no_picture() {
        for beginning in [
            b"".as_slice(),
            b"\x89",
            b"A text about pictures, such as PNG and GIF89a",
            b"GIF8 is how the notes about this format begin",
            b"GIF8\x01\0\x01\0\0\0\0\0\0",
            b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n1 0 obj",
            b"BM\x36\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0",
            b"<svg xmlns=\"http://www.w3.org/2000/svg\">",
            // Videos begin like a HEIC.
            b"\0\0\0\x18ftypmp42\0\0\0\0mp42isom",
            b"\0\0\0\x20ftypisom\0\0\x02\0isomiso2",
            b"\0\0\0\x14ftypqt  \0\0\x02\0qt  \0\0",
        ] {
            assert_eq!(Format::of(beginning), None, "{beginning:?}");
        }
    }

    #[test]
    fn a_picture_with_too_many_pixels_is_refused() {
        for (width, height) in [(50_000, 50_000), (12_000, 10_001), (u32::MAX, u32::MAX)] {
            let side = longer_side(&png(width, height));
            assert!(matches!(side, Err(AttachError::LargePicture)), "{side:?}");
        }
        for (width, height) in [(12_000, 10_000), (10_000, 12_000)] {
            let side = longer_side(&png(width, height));
            assert!(matches!(side, Ok(12_000)), "{side:?}");
        }
    }

    #[test]
    fn a_picture_without_a_size_is_damaged() {
        for picture in [&png(800, 600)[..20], &png(0, 600), &png(800, 0), b"GIF89a"] {
            let side = longer_side(picture);
            assert!(matches!(side, Err(AttachError::Damaged)), "{side:?}");
        }
    }
}
