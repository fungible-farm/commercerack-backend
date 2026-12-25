//! Product media: `POST /admin/api/v1/products/{id}/media` (multipart), `DELETE …/media/{media_id}`,
//! and `GET /media/{*key}` for local stores.
//!
//! Upload checks, in order: body limit (axum) → `file` part size (streamed, aborts past the limit) →
//! declared content type ∈ jpeg/png/gif/webp → magic bytes match the declared type → header
//! dimensions ≤ 12000 px → decode (allocation-capped) for the thumbnail. Objects are written before
//! the row; if the row insert fails they are deleted again.

use axum::Json;
use axum::extract::{DefaultBodyLimit, Multipart, Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use commercerack_auth::{Role, Staff};
use commercerack_catalog::{self as catalog, NewMedia, repo};
use commercerack_core::{Error, new_id};
use commercerack_media::{self as media, ImageKind, MediaError};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};
use uuid::Uuid;

use crate::AppState;
use crate::extract::{commit, staff_tx, tx};

/// Hard ceiling on the request body for these routes (axum → 413). The configured
/// `media_max_bytes` is enforced while streaming the `file` part (→ 422).
const BODY_CEILING: usize = 64 * 1024 * 1024;
/// `alt` part cap (bytes); the column allows 512 chars.
const ALT_CAP: usize = 4096;

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(upload))
        .routes(routes!(delete))
        .layer(DefaultBodyLimit::max(BODY_CEILING))
}

#[derive(ToSchema)]
#[allow(dead_code)] // OpenAPI shape of the multipart body
pub struct UploadForm {
    /// jpeg, png, gif or webp; the part's Content-Type must match the bytes.
    #[schema(value_type = String, format = Binary)]
    file: Vec<u8>,
    /// Alt text (≤ 512 chars).
    alt: Option<String>,
}

fn bad(e: &MediaError) -> Error {
    Error::invalid(e.to_string())
}

fn internal(e: impl std::fmt::Display) -> Error {
    Error::Internal(e.to_string())
}

struct Upload {
    bytes: Vec<u8>,
    content_type: String,
    alt: String,
}

/// Read a part, failing as soon as it exceeds `limit` bytes.
async fn read_capped(
    field: &mut axum::extract::multipart::Field<'_>,
    limit: usize,
) -> Result<Vec<u8>, Error> {
    let mut buf = Vec::new();
    while let Some(chunk) = field
        .chunk()
        .await
        .map_err(|e| Error::invalid(e.body_text()))?
    {
        buf.extend_from_slice(&chunk);
        if buf.len() > limit {
            return Err(bad(&MediaError::TooLarge {
                size: buf.len(),
                limit,
            }));
        }
    }
    Ok(buf)
}

async fn read_form(mut mp: Multipart, limit: usize) -> Result<Upload, Error> {
    let mut file: Option<(Vec<u8>, String)> = None;
    let mut alt = String::new();
    while let Some(mut field) = mp
        .next_field()
        .await
        .map_err(|e| Error::invalid(e.body_text()))?
    {
        match field.name() {
            Some("file") => {
                if file.is_some() {
                    return Err(Error::invalid("exactly one file part"));
                }
                let ct = field.content_type().unwrap_or_default().to_owned();
                file = Some((read_capped(&mut field, limit).await?, ct));
            }
            Some("alt") => {
                let b = read_capped(&mut field, ALT_CAP).await?;
                alt = String::from_utf8(b).map_err(|_| Error::invalid("alt: not UTF-8"))?;
            }
            _ => {} // ignore unknown parts
        }
    }
    let (bytes, content_type) = file.ok_or_else(|| Error::invalid("missing `file` part"))?;
    Ok(Upload {
        bytes,
        content_type,
        alt,
    })
}

fn url(base: &str, key: &str) -> String {
    format!("{}/{key}", base.trim_end_matches('/'))
}

/// Upload an image (multipart `file` + optional `alt`); appended after existing images. Admin only.
#[utoipa::path(post, path = "/products/{id}/media", tag = "admin", security(("bearer" = [])),
    request_body(content = UploadForm, content_type = "multipart/form-data"),
    responses((status = 201, body = catalog::Media), (status = 404), (status = 413, description = "body over limit"),
        (status = 422, description = "type not allowed, bytes do not match type, too large, undecodable")))]
async fn upload(
    State(st): State<AppState>,
    s: Staff,
    Path(product_id): Path<Uuid>,
    mp: Multipart,
) -> Result<(StatusCode, Json<catalog::Media>), Error> {
    s.require(Role::Admin)?;
    // 404 before reading the body or touching storage
    let mut t = tx(&st, s.shop_id).await?;
    let exists: Option<i32> = sqlx::query_scalar("SELECT 1 FROM products WHERE id = $1")
        .bind(product_id)
        .fetch_optional(&mut *t)
        .await
        .map_err(commercerack_db::map_err)?;
    exists.ok_or(Error::NotFound)?;
    drop(t);

    let up = read_form(mp, st.cfg.media_max_bytes).await?;
    let kind =
        media::check(&up.content_type, &up.bytes, st.cfg.media_max_bytes).map_err(|e| bad(&e))?;
    let (width, height) = media::dimensions(&up.bytes, kind).map_err(|e| bad(&e))?;
    let px = st.cfg.media_thumb_px;
    let bytes = up.bytes;
    let (bytes, thumb) = tokio::task::spawn_blocking(move || {
        let t = media::thumbnail(&bytes, kind, px);
        (bytes, t)
    })
    .await
    .map_err(internal)?;
    let thumb = thumb.map_err(|e| bad(&e))?;

    let id = new_id();
    let prefix = format!("{}/{product_id}/{id}", s.shop_id);
    let key = format!("{prefix}.{}", kind.ext());
    let thumb_key = format!("{prefix}_thumb.{}", thumb.kind.ext());
    let base = &st.cfg.media_public_url;
    let m = NewMedia {
        id,
        alt: up.alt,
        content_type: kind.mime().to_owned(),
        byte_size: i32::try_from(bytes.len()).map_err(internal)?,
        width: i32::try_from(width).map_err(internal)?,
        height: i32::try_from(height).map_err(internal)?,
        url: url(base, &key),
        thumb_url: url(base, &thumb_key),
        key,
        thumb_key,
    };
    st.media.put(&m.key, bytes).await.map_err(internal)?;
    st.media
        .put(&m.thumb_key, thumb.bytes)
        .await
        .map_err(internal)?;
    let saved = async {
        let mut t = staff_tx(&st, &s).await?;
        let out = repo::add_media(&mut t, s.shop_id, product_id, &m).await?;
        commit(t).await?;
        Ok::<_, Error>(out)
    }
    .await;
    match saved {
        Ok(out) => Ok((StatusCode::CREATED, Json(out))),
        Err(e) => {
            let _ = st.media.delete(&m.key).await;
            let _ = st.media.delete(&m.thumb_key).await;
            Err(e)
        }
    }
}

/// Remove an image (row first, then the objects). Admin only.
#[utoipa::path(delete, path = "/products/{id}/media/{media_id}", tag = "admin", security(("bearer" = [])),
    responses((status = 204), (status = 404)))]
async fn delete(
    State(st): State<AppState>,
    s: Staff,
    Path((product_id, media_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, Error> {
    s.require(Role::Admin)?;
    let mut t = staff_tx(&st, &s).await?;
    let (key, thumb) = repo::delete_media(&mut t, product_id, media_id).await?;
    commit(t).await?;
    for k in [key, thumb] {
        if let Err(e) = st.media.delete(&k).await {
            tracing::warn!(key = k, error = %e, "media object left behind");
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /media/{*key}` for local stores. Keys are immutable (uuid per upload) → long cache.
pub async fn serve(State(st): State<AppState>, Path(key): Path<String>) -> Response {
    let Some(kind) = key
        .rsplit_once('.')
        .and_then(|(_, ext)| ImageKind::from_ext(ext))
    else {
        return Error::NotFound.into_response();
    };
    match st.media.get(&key).await {
        Ok(b) => (
            [
                (header::CONTENT_TYPE, HeaderValue::from_static(kind.mime())),
                (
                    header::CACHE_CONTROL,
                    HeaderValue::from_static("public, max-age=31536000, immutable"),
                ),
                (
                    header::X_CONTENT_TYPE_OPTIONS,
                    HeaderValue::from_static("nosniff"),
                ),
            ],
            b,
        )
            .into_response(),
        Err(_) => Error::NotFound.into_response(), // missing, or invalid key such as `..`
    }
}
