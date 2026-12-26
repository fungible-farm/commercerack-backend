//! Magic-byte detection. Only these four formats are accepted.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImageKind {
    Jpeg,
    Png,
    Gif,
    Webp,
}

impl ImageKind {
    pub const ALL: [ImageKind; 4] = [
        ImageKind::Jpeg,
        ImageKind::Png,
        ImageKind::Gif,
        ImageKind::Webp,
    ];

    #[must_use]
    pub fn mime(self) -> &'static str {
        match self {
            ImageKind::Jpeg => "image/jpeg",
            ImageKind::Png => "image/png",
            ImageKind::Gif => "image/gif",
            ImageKind::Webp => "image/webp",
        }
    }

    #[must_use]
    pub fn ext(self) -> &'static str {
        match self {
            ImageKind::Jpeg => "jpg",
            ImageKind::Png => "png",
            ImageKind::Gif => "gif",
            ImageKind::Webp => "webp",
        }
    }

    /// Formats this build can decode (cargo features `gif`, `webp`), so the ones staff may upload.
    /// Files stored earlier in another format are still served.
    pub const DECODED: &'static [ImageKind] = &[
        ImageKind::Jpeg,
        ImageKind::Png,
        #[cfg(feature = "gif")]
        ImageKind::Gif,
        #[cfg(feature = "webp")]
        ImageKind::Webp,
    ];

    /// Content type from a file extension (for serving stored keys).
    #[must_use]
    pub fn from_ext(ext: &str) -> Option<ImageKind> {
        ImageKind::ALL.into_iter().find(|k| k.ext() == ext)
    }

    /// `image/jpeg` (also `image/jpg`), parameters ignored, case-insensitive.
    #[must_use]
    pub fn from_mime(m: &str) -> Option<ImageKind> {
        let base = m
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if base == "image/jpg" {
            return Some(ImageKind::Jpeg);
        }
        ImageKind::ALL.into_iter().find(|k| k.mime() == base)
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum MediaError {
    #[error("file is empty")]
    Empty,
    #[error("file is {size} bytes; limit is {limit}")]
    TooLarge { size: usize, limit: usize },
    #[error("unsupported content type {0:?} (jpeg, png, gif, webp)")]
    UnsupportedType(String),
    #[error("content is not a jpeg, png, gif or webp image")]
    NotAnImage,
    #[error("declared {declared} but content is {actual}")]
    Mismatch {
        declared: &'static str,
        actual: &'static str,
    },
    #[error("image: {0}")]
    Decode(String),
}

/// Detect the format from leading magic bytes.
#[must_use]
pub fn sniff(b: &[u8]) -> Option<ImageKind> {
    if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(ImageKind::Jpeg)
    } else if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(ImageKind::Png)
    } else if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        Some(ImageKind::Gif)
    } else if b.len() >= 12 && b.starts_with(b"RIFF") && &b[8..12] == b"WEBP" {
        Some(ImageKind::Webp)
    } else {
        None
    }
}

/// Non-empty and `<= limit` bytes.
pub fn check_size(size: usize, limit: usize) -> Result<(), MediaError> {
    if size == 0 {
        return Err(MediaError::Empty);
    }
    if size > limit {
        return Err(MediaError::TooLarge { size, limit });
    }
    Ok(())
}

/// The declared type, if it is one of `decoded` (callers pass [`ImageKind::DECODED`]).
pub fn accepted(declared: &str, decoded: &[ImageKind]) -> Result<ImageKind, MediaError> {
    ImageKind::from_mime(declared)
        .filter(|k| decoded.contains(k))
        .ok_or_else(|| MediaError::UnsupportedType(declared.into()))
}

/// Validate an upload: non-empty, `<= limit` bytes, declared type supported and equal to the sniffed type.
pub fn check(declared: &str, b: &[u8], limit: usize) -> Result<ImageKind, MediaError> {
    check_size(b.len(), limit)?;
    let want = accepted(declared, ImageKind::DECODED)?;
    let got = sniff(b).ok_or(MediaError::NotAnImage)?;
    if want != got {
        return Err(MediaError::Mismatch {
            declared: want.mime(),
            actual: got.mime(),
        });
    }
    Ok(got)
}
