//! Domain error shared across crates; `commercerack-api` maps it to HTTP status + JSON.

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("not found")]
    NotFound,
    #[error("invalid input: {0}")]
    Invalid(String),
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("unauthorized")]
    Unauthorized,
    #[error("forbidden")]
    Forbidden,
    #[error("too many requests; retry later")]
    RateLimited,
    /// Nothing was changed; the same request may work a moment later.
    #[error("busy; retry in a moment")]
    Busy,
    #[error("internal: {0}")]
    Internal(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    pub fn invalid(msg: impl Into<String>) -> Self {
        Self::Invalid(msg.into())
    }
    pub fn conflict(msg: impl Into<String>) -> Self {
        Self::Conflict(msg.into())
    }
}

/// JSON error body: `{"error": {"code": "not_found", "message": "not found"}}`.
#[cfg(feature = "http")]
impl axum::response::IntoResponse for Error {
    fn into_response(self) -> axum::response::Response {
        use axum::http::StatusCode as S;
        let (status, code) = match &self {
            Error::NotFound => (S::NOT_FOUND, "not_found"),
            Error::Invalid(_) => (S::UNPROCESSABLE_ENTITY, "invalid"),
            Error::Conflict(_) => (S::CONFLICT, "conflict"),
            Error::Unauthorized => (S::UNAUTHORIZED, "unauthorized"),
            Error::Forbidden => (S::FORBIDDEN, "forbidden"),
            Error::RateLimited => (S::TOO_MANY_REQUESTS, "rate_limited"),
            Error::Busy => (S::SERVICE_UNAVAILABLE, "busy"),
            Error::Internal(_) => (S::INTERNAL_SERVER_ERROR, "internal"),
        };
        // 🚩 never leak internal detail (SQL, paths) to clients
        let message = if matches!(self, Error::Internal(_)) {
            tracing::error!(error = %self, "internal error");
            "internal error".to_owned()
        } else {
            self.to_string()
        };
        (
            status,
            axum::Json(serde_json::json!({ "error": { "code": code, "message": message } })),
        )
            .into_response()
    }
}
