//! Upload validation (fixtures/check_cases.json), thumbnails, storage. Pure + in-memory/tempdir only.

use std::io::Cursor;

use commercerack_media::image_ops::{MAX_DIM, fit};
use commercerack_media::{
    ImageKind, MediaError, Store, accepted, check, dimensions, sniff, thumbnail,
};
use image::{DynamicImage, ImageFormat, RgbImage, RgbaImage};
use proptest::prelude::*;
use serde_json::Value;

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex"))
        .collect()
}

fn encode(img: &DynamicImage, f: ImageFormat) -> Vec<u8> {
    let mut b = Vec::new();
    img.write_to(&mut Cursor::new(&mut b), f).expect("encode");
    b
}

#[test]
fn check_cases() {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/check_cases.json")).expect("cases");
    for c in cases {
        let got = check(
            c["declared"].as_str().expect("declared"),
            &hex(c["hex"].as_str().expect("hex")),
            usize::try_from(c["limit"].as_u64().expect("limit")).expect("usize"),
        );
        match (c["want"].as_str(), c["err"].as_str()) {
            (Some(w), _) => assert_eq!(got.map(ImageKind::mime), Ok(w), "{}", c["why"]),
            (_, Some(e)) => assert_eq!(
                got.map_err(|x| x.to_string()),
                Err(e.to_owned()),
                "{}",
                c["why"]
            ),
            _ => panic!("case needs want or err: {c}"),
        }
    }
}

#[test]
fn a_format_without_a_decoder_is_refused() {
    let small = [ImageKind::Jpeg, ImageKind::Png];
    assert_eq!(accepted("image/png", &small), Ok(ImageKind::Png));
    for m in ["image/gif", "image/webp", "text/html"] {
        assert_eq!(
            accepted(m, &small),
            Err(MediaError::UnsupportedType(m.into()))
        );
    }
    for k in small {
        assert!(ImageKind::DECODED.contains(&k), "{k:?}");
    }
    let built = |k| ImageKind::DECODED.contains(&k);
    assert_eq!(built(ImageKind::Gif), cfg!(feature = "gif"));
    assert_eq!(built(ImageKind::Webp), cfg!(feature = "webp"));
}

#[test]
fn real_encodings_sniff_and_measure() {
    let rgb = DynamicImage::ImageRgb8(RgbImage::new(30, 20));
    for (f, k) in [
        (ImageFormat::Png, ImageKind::Png),
        (ImageFormat::Jpeg, ImageKind::Jpeg),
        (ImageFormat::Gif, ImageKind::Gif),
        (ImageFormat::WebP, ImageKind::Webp),
    ] {
        let img = if f == ImageFormat::WebP || f == ImageFormat::Gif {
            DynamicImage::ImageRgba8(rgb.to_rgba8())
        } else {
            rgb.clone()
        };
        let b = encode(&img, f);
        assert_eq!(sniff(&b), Some(k), "{f:?}");
        assert_eq!(dimensions(&b, k), Ok((30, 20)), "{f:?}");
        assert_eq!(ImageKind::from_ext(k.ext()), Some(k));
        assert_eq!(ImageKind::from_mime(k.mime()), Some(k));
    }
}

#[test]
fn thumbnail_keeps_aspect_and_alpha() {
    let wide = DynamicImage::ImageRgba8(RgbaImage::new(1200, 600));
    let t = thumbnail(&encode(&wide, ImageFormat::Png), ImageKind::Png, 400).expect("thumb");
    assert_eq!((t.width, t.height, t.kind), (400, 200, ImageKind::Png));
    assert_eq!(sniff(&t.bytes), Some(ImageKind::Png));
    let tall = DynamicImage::ImageRgb8(RgbImage::new(300, 900));
    let t = thumbnail(&encode(&tall, ImageFormat::Jpeg), ImageKind::Jpeg, 400).expect("thumb");
    assert_eq!((t.width, t.height, t.kind), (134, 400, ImageKind::Jpeg));
    assert_eq!(dimensions(&t.bytes, ImageKind::Jpeg), Ok((134, 400)));
    let small = DynamicImage::ImageRgb8(RgbImage::new(50, 40));
    let t = thumbnail(&encode(&small, ImageFormat::Png), ImageKind::Png, 400).expect("thumb");
    assert_eq!((t.width, t.height), (50, 40), "never upscales");
}

#[test]
fn oversized_and_corrupt_images_rejected() {
    let edge = DynamicImage::ImageLuma8(image::GrayImage::new(MAX_DIM, 1));
    assert_eq!(
        dimensions(&encode(&edge, ImageFormat::Png), ImageKind::Png),
        Ok((MAX_DIM, 1)),
        "limit is inclusive"
    );
    let tall = DynamicImage::ImageLuma8(image::GrayImage::new(1, MAX_DIM + 1));
    assert!(
        dimensions(&encode(&tall, ImageFormat::Png), ImageKind::Png).is_err(),
        "height limited too"
    );
    let huge = DynamicImage::ImageLuma8(image::GrayImage::new(MAX_DIM + 1, 1));
    let b = encode(&huge, ImageFormat::Png);
    assert!(matches!(
        dimensions(&b, ImageKind::Png),
        Err(MediaError::Decode(_))
    ));
    assert!(matches!(
        thumbnail(&b, ImageKind::Png, 400),
        Err(MediaError::Decode(_))
    ));
    let mut trunc = encode(
        &DynamicImage::ImageRgb8(RgbImage::new(64, 64)),
        ImageFormat::Png,
    );
    trunc.truncate(40);
    assert!(thumbnail(&trunc, ImageKind::Png, 400).is_err());
}

#[tokio::test]
async fn stores_round_trip_and_reject_traversal() {
    let dir = std::env::temp_dir().join(format!("crk-media-{}", std::process::id()));
    for url in ["memory:".to_owned(), format!("file://{}", dir.display())] {
        let s = Store::from_url(&url).expect("store");
        assert!(s.local);
        s.put("shop/p/m.png", b"abc".to_vec()).await.expect("put");
        assert_eq!(&s.get("shop/p/m.png").await.expect("get")[..], b"abc");
        assert!(s.get("../etc/passwd").await.is_err(), "{url}");
        assert!(matches!(
            s.get("shop/p/none.png").await,
            Err(commercerack_media::store::StoreError::NotFound)
        ));
        s.delete("shop/p/m.png").await.expect("delete");
        s.delete("shop/p/m.png")
            .await
            .expect("delete is idempotent");
        assert!(s.get("shop/p/m.png").await.is_err());
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(Store::from_url("ftp://x").is_err());
}

proptest! {
    #[test]
    fn sniff_reads_only_the_prefix(k in prop::sample::select(ImageKind::ALL.to_vec()), tail in prop::collection::vec(any::<u8>(), 0..64)) {
        let mut b = match k {
            ImageKind::Jpeg => vec![0xFF, 0xD8, 0xFF],
            ImageKind::Png => b"\x89PNG\r\n\x1a\n".to_vec(),
            ImageKind::Gif => b"GIF89a".to_vec(),
            ImageKind::Webp => b"RIFF\0\0\0\0WEBP".to_vec(),
        };
        b.extend(tail);
        prop_assert_eq!(sniff(&b), Some(k));
        prop_assert_eq!(check(k.mime(), &b, b.len()), Ok(k));
        prop_assert_eq!(check(k.mime(), &b, b.len() - 1), Err(MediaError::TooLarge { size: b.len(), limit: b.len() - 1 }));
        for other in ImageKind::ALL.into_iter().filter(|o| *o != k) {
            prop_assert_eq!(check(other.mime(), &b, b.len()), Err(MediaError::Mismatch { declared: other.mime(), actual: k.mime() }), "declared {:?}", other);
        }
    }

    #[test]
    fn fit_bounds_aspect_and_no_upscale(w in 1u32..20_000, h in 1u32..20_000, max in 1u32..2_000) {
        let (nw, nh) = fit(w, h, max);
        prop_assert!(nw >= 1 && nh >= 1);
        prop_assert!(nw <= max.max(w.min(max)) && nh <= max.max(h.min(max)));
        prop_assert!(nw <= w && nh <= h, "never upscales");
        if w <= max && h <= max {
            prop_assert_eq!((nw, nh), (w, h));
        } else {
            prop_assert_eq!(nw.max(nh), max, "long side hits the box");
            // aspect within one pixel of rounding on the short side
            let exact = f64::from(w.min(h)) * f64::from(max) / f64::from(w.max(h));
            prop_assert!((f64::from(nw.min(nh)) - exact).abs() < 1.0 + f64::EPSILON || nw.min(nh) == 1);
        }
    }
}

/// Signing needs no network, and shows bucket, prefix, endpoint and credentials.
async fn signed(url: &str, vars: &[(&str, &str)]) -> String {
    let vars = vars.iter().map(|(k, v)| ((*k).into(), (*v).into()));
    Store::from_vars(url, vars)
        .expect("store")
        .upload_url("shop/p", "image/png", std::time::Duration::from_secs(60))
        .await
        .expect("signed")
        .expect("S3 signs")
}

const LAMBDA_ROLE: [(&str, &str); 4] = [
    ("AWS_ACCESS_KEY_ID", "role"),
    ("AWS_SECRET_ACCESS_KEY", "s"),
    ("AWS_SESSION_TOKEN", "session"),
    ("AWS_REGION", "ap-southeast-4"),
];

#[tokio::test]
async fn s3_keys_go_below_the_prefix() {
    for (url, path) in [
        ("s3://b", "/b/shop/p?"),
        ("s3://b/", "/b/shop/p?"),
        ("s3://b/media", "/b/media/shop/p?"),
        ("s3://b/a/media/", "/b/a/media/shop/p?"),
    ] {
        let signed = signed(url, &LAMBDA_ROLE).await;
        assert!(signed.contains(path), "{url} → {signed}");
    }
    let vars = LAMBDA_ROLE.map(|(k, v)| (k.to_owned(), v.to_owned()));
    assert!(Store::from_vars("s3://b/../x//y", vars).is_err());
}

/// On Lambda the plain `AWS_*` variables are the function's role: useless for a bucket elsewhere (R2).
#[tokio::test]
async fn own_bucket_credentials_replace_the_hosts() {
    let host = signed("s3://b", &LAMBDA_ROLE).await;
    assert!(host.contains("ap-southeast-4"), "{host}");
    assert!(host.contains("X-Amz-Credential=role"), "{host}");
    assert!(host.contains("X-Amz-Security-Token=session"), "{host}");

    let mut vars = LAMBDA_ROLE.to_vec();
    vars.extend([
        ("CRK_MEDIA_AWS_ACCESS_KEY_ID", "bucket"),
        ("CRK_MEDIA_AWS_SECRET_ACCESS_KEY", "s"),
        ("CRK_MEDIA_AWS_REGION", "auto"),
        ("CRK_MEDIA_AWS_ENDPOINT", "https://acct.r2.example"),
    ]);
    let own = signed("s3://b/media", &vars).await;
    assert!(
        own.starts_with("https://acct.r2.example/b/media/shop/p?"),
        "{own}"
    );
    assert!(own.contains("X-Amz-Credential=bucket"), "{own}");
    assert!(!own.contains("X-Amz-Security-Token"), "{own}");
}
