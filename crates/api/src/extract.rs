//! JSON body extractor whose rejection uses the API error envelope (axum's default is plain text).

use axum::extract::{FromRequest, Request};
use commercerack_auth::Staff;
use commercerack_core::Error;
use commercerack_db::Tx;
use serde::de::DeserializeOwned;
use uuid::Uuid;

use crate::AppState;

pub struct Body<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequest<S> for Body<T> {
    type Rejection = Error;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        axum::Json::<T>::from_request(req, state)
            .await
            .map(|axum::Json(v)| Body(v))
            .map_err(|e| Error::invalid(e.body_text()))
    }
}

pub async fn tx(st: &AppState, shop_id: Uuid) -> Result<Tx, Error> {
    commercerack_db::tenant_tx(&st.pool, shop_id)
        .await
        .map_err(commercerack_db::map_err)
}

/// Tenant tx for an admin request; a change is recorded in `audit_log` inside it.
pub async fn staff_tx(st: &AppState, s: &Staff) -> Result<Tx, Error> {
    let mut t = tx(st, s.shop_id).await?;
    commercerack_auth::audit::record(&mut t, s).await?;
    Ok(t)
}

pub async fn commit(t: Tx) -> Result<(), Error> {
    t.commit().await.map_err(commercerack_db::map_err)
}
