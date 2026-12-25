//! Object storage for media bytes.

use std::sync::Arc;

use std::time::Duration;

use bytes::Bytes;
use object_store::aws::{AmazonS3, AmazonS3Builder};
use object_store::path::Path;
use object_store::signer::{HeaderName, HeaderValue, Method, SignedUrlOptions, Signer};
use object_store::{
    Attribute, AttributeValue, Attributes, ObjectStore, ObjectStoreExt, PutOptions, PutPayload,
};

use crate::sniff::ImageKind;

const CONTENT_TYPE: HeaderName = HeaderName::from_static("content-type");

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("media store config: {0}")]
    Config(String),
    #[error("not found")]
    NotFound,
    #[error("object store: {0}")]
    Backend(#[from] object_store::Error),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

/// Cheap to clone.
#[derive(Clone, Debug)]
pub struct Store {
    inner: Arc<dyn ObjectStore>,
    /// The same store when it can sign URLs for browsers (S3).
    s3: Option<Arc<AmazonS3>>,
    /// Local stores are served by the API at `/media/*`.
    pub local: bool,
}

impl Store {
    /// `file://<dir>` (created if missing), `s3://<bucket>[/prefix]` (AWS_* env: region, keys,
    /// `AWS_ENDPOINT` + `AWS_ALLOW_HTTP=true` for MinIO), or `memory:`.
    ///
    /// # Errors
    /// Unknown scheme or backend construction failure.
    pub fn from_url(url: &str) -> Result<Self, StoreError> {
        if url == "memory:" {
            return Ok(Self {
                inner: Arc::new(object_store::memory::InMemory::new()),
                s3: None,
                local: true,
            });
        }
        if let Some(dir) = url.strip_prefix("file://") {
            std::fs::create_dir_all(dir)?;
            let fs = object_store::local::LocalFileSystem::new_with_prefix(dir)?;
            return Ok(Self {
                inner: Arc::new(fs),
                s3: None,
                local: true,
            });
        }
        if url.starts_with("s3://") {
            return Self::s3(AmazonS3Builder::from_env().with_url(url));
        }
        Err(StoreError::Config(format!(
            "unsupported media store URL (file://, s3://, memory:): {}",
            url.split(':').next().unwrap_or_default()
        )))
    }

    /// # Errors
    /// Incomplete settings (bucket, credentials).
    pub fn s3(b: AmazonS3Builder) -> Result<Self, StoreError> {
        let s3 = Arc::new(b.build()?);
        Ok(Self {
            inner: s3.clone(),
            s3: Some(s3),
            local: false,
        })
    }

    /// A URL to which a browser can `PUT` a file of `content_type` as `key`, past the API and its request
    /// limits. `None` when the store cannot do that (local files). The type is part of the signature, so
    /// nothing else (HTML, say) can be stored with it. The size is not (`object_store` refuses to sign
    /// `content-length`): check `size` before reading what arrived.
    ///
    /// # Errors
    /// Invalid key or signing failure.
    pub async fn upload_url(
        &self,
        key: &str,
        content_type: &'static str,
        valid_for: Duration,
    ) -> Result<Option<String>, StoreError> {
        let Some(s3) = &self.s3 else { return Ok(None) };
        let options = SignedUrlOptions::default()
            .with_signed_header(CONTENT_TYPE, HeaderValue::from_static(content_type));
        let url = s3
            .signed_url_opts(Method::PUT, &Self::path(key)?, valid_for, &options)
            .await?;
        Ok(Some(url.into()))
    }

    fn path(key: &str) -> Result<Path, StoreError> {
        Path::parse(key).map_err(|e| StoreError::Config(e.to_string()))
    }

    /// Store `bytes`; S3 serves them with the content type of the key's extension.
    ///
    /// # Errors
    /// Invalid key or backend failure.
    pub async fn put(&self, key: &str, bytes: Vec<u8>) -> Result<(), StoreError> {
        let kind = key
            .rsplit_once('.')
            .and_then(|(_, ext)| ImageKind::from_ext(ext));
        let mut attributes = Attributes::new();
        // the local file system stores no attributes and refuses them
        if let (Some(k), Some(_)) = (kind, &self.s3) {
            attributes.insert(Attribute::ContentType, AttributeValue::from(k.mime()));
        }
        let options = PutOptions {
            attributes,
            ..PutOptions::default()
        };
        self.inner
            .put_opts(&Self::path(key)?, PutPayload::from(bytes), options)
            .await?;
        Ok(())
    }

    /// Copy an object, content type included.
    ///
    /// # Errors
    /// Missing source, invalid key or backend failure.
    pub async fn copy(&self, from: &str, to: &str) -> Result<(), StoreError> {
        self.inner
            .copy(&Self::path(from)?, &Self::path(to)?)
            .await?;
        Ok(())
    }

    /// Size in bytes, without reading the object; `None` when there is none.
    ///
    /// # Errors
    /// Invalid key or backend failure.
    pub async fn size(&self, key: &str) -> Result<Option<u64>, StoreError> {
        match self.inner.head(&Self::path(key)?).await {
            Ok(m) => Ok(Some(m.size)),
            Err(object_store::Error::NotFound { .. }) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// # Errors
    /// `NotFound`, invalid key (`..`, empty segments) or backend failure.
    pub async fn get(&self, key: &str) -> Result<Bytes, StoreError> {
        match self.inner.get(&Self::path(key)?).await {
            Ok(r) => Ok(r.bytes().await?),
            Err(object_store::Error::NotFound { .. }) => Err(StoreError::NotFound),
            Err(e) => Err(e.into()),
        }
    }

    /// Missing keys are not an error.
    ///
    /// # Errors
    /// Invalid key or backend failure.
    pub async fn delete(&self, key: &str) -> Result<(), StoreError> {
        match self.inner.delete(&Self::path(key)?).await {
            Ok(()) | Err(object_store::Error::NotFound { .. }) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}
