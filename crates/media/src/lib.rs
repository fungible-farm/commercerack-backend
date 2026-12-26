//! commercerack-media: uploaded product images.
//!
//! - `sniff`/`check`: the declared content type must match the file's magic bytes (jpeg, png, gif, webp);
//!   size capped by the caller's limit. Pure, so property- and mutation-tested.
//! - `thumbnail`: decode with dimension + allocation limits (decompression bombs), fit within a box,
//!   re-encode (PNG if the image has alpha, else JPEG).
//! - `Store`: object_store behind `file://dir` (served by the API at `/media/*`), `s3://bucket`
//!   (credentials/endpoint from `AWS_*` env, e.g. MinIO), or `memory:` (tests).

pub mod image_ops;
pub mod sniff;
pub mod store;

pub use image_ops::{Thumb, dimensions, thumbnail};
pub use sniff::{ImageKind, MediaError, accepted, check, check_size, sniff};
pub use store::Store;
