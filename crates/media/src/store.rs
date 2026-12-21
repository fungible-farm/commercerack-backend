//! Object storage for media bytes.

use std::sync::Arc;

use bytes::Bytes;
use object_store::path::Path;
use object_store::{ObjectStore, ObjectStoreExt, PutPayload};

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
                local: true,
            });
        }
        if let Some(dir) = url.strip_prefix("file://") {
            std::fs::create_dir_all(dir)?;
            let fs = object_store::local::LocalFileSystem::new_with_prefix(dir)?;
            return Ok(Self {
                inner: Arc::new(fs),
                local: true,
            });
        }
        if url.starts_with("s3://") {
            let s3 = object_store::aws::AmazonS3Builder::from_env()
                .with_url(url)
                .build()?;
            return Ok(Self {
                inner: Arc::new(s3),
                local: false,
            });
        }
        Err(StoreError::Config(format!(
            "unsupported media store URL (file://, s3://, memory:): {}",
            url.split(':').next().unwrap_or_default()
        )))
    }

    fn path(key: &str) -> Result<Path, StoreError> {
        Path::parse(key).map_err(|e| StoreError::Config(e.to_string()))
    }

    /// # Errors
    /// Invalid key or backend failure.
    pub async fn put(&self, key: &str, bytes: Vec<u8>) -> Result<(), StoreError> {
        self.inner
            .put(&Self::path(key)?, PutPayload::from(bytes))
            .await?;
        Ok(())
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
