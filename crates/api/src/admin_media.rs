//! Product media: `POST /admin/api/v1/products/{id}/media` (multipart), `DELETE …/media/{media_id}`,
//! and `GET /media/{*key}` for local stores.
//!
//! Upload checks, in order: body limit (axum) → `file` part size (streamed, aborts past the limit) →
//! declared content type ∈ jpeg/png/gif/webp → magic bytes match the declared type → header
//! dimensions ≤ 12000 px → decode (allocation-capped) for the thumbnail. Objects are written before
//! the row; if the row insert fails they are deleted again.
//!
//! Images above a host's request limit (AWS Lambda: 6 MB) go straight to S3 through a signed URL and
//! are then added with `…/media/uploads/{upload_id}`, after the same checks.

use std::time::Duration;

use axum::Json;
use axum::extract::{DefaultBodyLimit, Multipart, Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use commercerack_auth::{Role, Staff};
use commercerack_catalog::desk::{self, MediaOrder};
use commercerack_catalog::{self as catalog, NewMedia, repo};
use commercerack_core::{Error, new_id};
use commercerack_media::{self as media, ImageKind, MediaError};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};
use uuid::Uuid;

use crate::AppState;
use crate::admin::currency;
use crate::extract::{Body, commit, staff_tx, tx};

/// Hard ceiling on the request body for these routes (axum → 413). The configured
/// `media_max_bytes` is enforced while streaming the `file` part (→ 422).
const BODY_CEILING: usize = 64 * 1024 * 1024;
/// `alt` part cap (bytes); the column allows 512 chars.
const ALT_CAP: usize = 4096;

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(upload, arrange))
        .routes(routes!(announce_upload))
        .routes(routes!(finish_upload))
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
    product_exists(&st, &s, product_id).await?;
    let up = read_form(mp, st.cfg.media_max_bytes).await?;
    let m = store(&st, &s, product_id, up).await?;
    Ok((StatusCode::CREATED, Json(m)))
}

/// Check the bytes, make the thumbnail, write both objects, then the row.
async fn store(
    st: &AppState,
    s: &Staff,
    product_id: Uuid,
    up: Upload,
) -> Result<catalog::Media, Error> {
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
        let mut t = staff_tx(st, s).await?;
        let out = repo::add_media(&mut t, s.shop_id, product_id, &m).await?;
        commit(t).await?;
        Ok::<_, Error>(out)
    }
    .await;
    if saved.is_err() {
        discard(st, [&m.key, &m.thumb_key]).await;
    }
    saved
}

/// Remove objects no row points to; a failure only leaves an orphan behind.
pub async fn discard<K: AsRef<str>>(st: &AppState, keys: impl IntoIterator<Item = K>) {
    for k in keys {
        if let Err(e) = st.media.delete(k.as_ref()).await {
            tracing::warn!(key = k.as_ref(), error = %e, "media object left behind");
        }
    }
}

async fn product_exists(st: &AppState, s: &Staff, id: Uuid) -> Result<(), Error> {
    let mut t = tx(st, s.shop_id).await?;
    let found: Option<i32> = sqlx::query_scalar("SELECT 1 FROM products WHERE id = $1")
        .bind(id)
        .fetch_optional(&mut *t)
        .await
        .map_err(commercerack_db::map_err)?;
    found.map(|_| ()).ok_or(Error::NotFound)
}

/// How long a browser has to send the file.
const UPLOAD_TTL: Duration = Duration::from_mins(15);

/// Where an announced upload lands before it is checked. The shop is part of the key, so an id of
/// another shop finds nothing.
fn pending_key(shop_id: Uuid, upload_id: Uuid) -> String {
    format!("uploads/{shop_id}/{upload_id}")
}

#[derive(Deserialize, ToSchema)]
pub struct NewUpload {
    /// image/jpeg, image/png, image/gif or image/webp.
    pub content_type: String,
    pub byte_size: usize,
}

#[derive(Serialize, ToSchema)]
pub struct UploadTicket {
    pub upload_id: Uuid,
    /// `PUT` the file here within 15 minutes, with the announced `Content-Type`.
    pub url: String,
}

/// Announce an image that is too big for a request to the API; the browser then sends it straight to
/// storage and calls `POST …/media/uploads/{upload_id}`. `null` = this server keeps files itself: use
/// `POST …/media`. Admin only.
#[utoipa::path(post, path = "/products/{id}/media/uploads", tag = "admin", security(("bearer" = [])),
    request_body = NewUpload, responses((status = 200, body = Option<UploadTicket>), (status = 404), (status = 422)))]
async fn announce_upload(
    State(st): State<AppState>,
    s: Staff,
    Path(product_id): Path<Uuid>,
    Body(b): Body<NewUpload>,
) -> Result<Json<Option<UploadTicket>>, Error> {
    s.require(Role::Admin)?;
    product_exists(&st, &s, product_id).await?;
    let kind = ImageKind::from_mime(&b.content_type)
        .ok_or_else(|| bad(&MediaError::UnsupportedType(b.content_type.clone())))?;
    media::check_size(b.byte_size, st.cfg.media_max_bytes).map_err(|e| bad(&e))?;
    let upload_id = new_id();
    let url = st
        .media
        .upload_url(&pending_key(s.shop_id, upload_id), kind.mime(), UPLOAD_TTL)
        .await
        .map_err(internal)?;
    Ok(Json(url.map(|url| UploadTicket { upload_id, url })))
}

#[derive(Deserialize, ToSchema)]
pub struct FinishUpload {
    pub content_type: String,
    /// Alt text (≤ 512 chars).
    #[serde(default)]
    pub alt: String,
}

/// Add an image the browser has sent to storage: the same checks as `POST …/media`. 404 when nothing
/// arrived. Admin only.
#[utoipa::path(post, path = "/products/{id}/media/uploads/{upload_id}", tag = "admin", security(("bearer" = [])),
    request_body = FinishUpload, responses((status = 201, body = catalog::Media), (status = 404), (status = 422)))]
async fn finish_upload(
    State(st): State<AppState>,
    s: Staff,
    Path((product_id, upload_id)): Path<(Uuid, Uuid)>,
    Body(b): Body<FinishUpload>,
) -> Result<(StatusCode, Json<catalog::Media>), Error> {
    s.require(Role::Admin)?;
    product_exists(&st, &s, product_id).await?;
    let key = pending_key(s.shop_id, upload_id);
    let size = st.media.size(&key).await.map_err(internal)?;
    let size = usize::try_from(size.ok_or(Error::NotFound)?).map_err(internal)?;
    let added = async {
        // before reading it into memory
        media::check_size(size, st.cfg.media_max_bytes).map_err(|e| bad(&e))?;
        let bytes = st.media.get(&key).await.map_err(internal)?.to_vec();
        let up = Upload {
            bytes,
            content_type: b.content_type,
            alt: b.alt,
        };
        store(&st, &s, product_id, up).await
    }
    .await;
    // refused or stored again under its own key: either way the first copy has served
    discard(&st, [&key]).await;
    added.map(|m| (StatusCode::CREATED, Json(m)))
}

/// Set the order and alt texts of all images; the first is the main one. 409 when images were added
/// or deleted meanwhile. Admin only.
#[utoipa::path(put, path = "/products/{id}/media", tag = "admin", security(("bearer" = [])),
    request_body = MediaOrder, responses((status = 200, body = Vec<catalog::Media>), (status = 404), (status = 409)))]
async fn arrange(
    State(st): State<AppState>,
    s: Staff,
    Path(product_id): Path<Uuid>,
    Body(b): Body<MediaOrder>,
) -> Result<Json<Vec<catalog::Media>>, Error> {
    s.require(Role::Admin)?;
    let cur = currency(&st, s.shop_id).await?;
    let mut t = staff_tx(&st, &s).await?;
    let m = desk::arrange_media(&mut t, cur, product_id, b).await?;
    commit(t).await?;
    Ok(Json(m))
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
    discard(&st, [key, thumb]).await;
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
