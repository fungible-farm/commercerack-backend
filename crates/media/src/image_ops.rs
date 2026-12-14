//! Decode with limits, read dimensions, make thumbnails.

use std::io::Cursor;

use image::{DynamicImage, ImageFormat, ImageReader, Limits};

use crate::sniff::{ImageKind, MediaError};

/// Largest accepted width/height; bigger images are rejected before full decode.
pub const MAX_DIM: u32 = 12_000;
/// Decoder allocation cap (bytes).
pub const MAX_ALLOC: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thumb {
    pub bytes: Vec<u8>,
    pub kind: ImageKind,
    pub width: u32,
    pub height: u32,
}

fn format(k: ImageKind) -> ImageFormat {
    match k {
        ImageKind::Jpeg => ImageFormat::Jpeg,
        ImageKind::Png => ImageFormat::Png,
        ImageKind::Gif => ImageFormat::Gif,
        ImageKind::Webp => ImageFormat::WebP,
    }
}

fn reader(b: &[u8], k: ImageKind) -> ImageReader<Cursor<&[u8]>> {
    let mut r = ImageReader::with_format(Cursor::new(b), format(k));
    let mut l = Limits::default();
    l.max_image_width = Some(MAX_DIM);
    l.max_image_height = Some(MAX_DIM);
    l.max_alloc = Some(MAX_ALLOC);
    r.limits(l);
    r
}

fn decode_err(e: &image::ImageError) -> MediaError {
    MediaError::Decode(e.to_string())
}

/// Width and height from the header (no full decode).
pub fn dimensions(b: &[u8], k: ImageKind) -> Result<(u32, u32), MediaError> {
    let (w, h) = reader(b, k).into_dimensions().map_err(|e| decode_err(&e))?;
    if w == 0 || h == 0 || w > MAX_DIM || h > MAX_DIM {
        return Err(MediaError::Decode(format!(
            "dimensions {w}x{h} out of range"
        )));
    }
    Ok((w, h))
}

/// Size that fits `(w, h)` inside `max`×`max`, keeping aspect ratio, never upscaling, min 1 px.
#[must_use]
pub fn fit(w: u32, h: u32, max: u32) -> (u32, u32) {
    if w <= max && h <= max {
        return (w, h);
    }
    let (w64, h64, m) = (u64::from(w), u64::from(h), u64::from(max));
    let (nw, nh) = if w >= h {
        (m, (h64 * m).div_ceil(w64).max(1))
    } else {
        ((w64 * m).div_ceil(h64).max(1), m)
    };
    (
        u32::try_from(nw).unwrap_or(max),
        u32::try_from(nh).unwrap_or(max),
    )
}

/// Decode and scale into `max`×`max` (PNG when the source has alpha, else JPEG).
pub fn thumbnail(b: &[u8], k: ImageKind, max: u32) -> Result<Thumb, MediaError> {
    let img: DynamicImage = reader(b, k).decode().map_err(|e| decode_err(&e))?;
    let (w, h) = fit(img.width(), img.height(), max);
    let small = img.resize_exact(w, h, image::imageops::FilterType::Triangle);
    let (out_kind, out) = if small.color().has_alpha() {
        (ImageKind::Png, small)
    } else {
        (ImageKind::Jpeg, DynamicImage::ImageRgb8(small.to_rgb8()))
    };
    let mut bytes = Vec::new();
    out.write_to(&mut Cursor::new(&mut bytes), format(out_kind))
        .map_err(|e| decode_err(&e))?;
    Ok(Thumb {
        bytes,
        kind: out_kind,
        width: w,
        height: h,
    })
}
