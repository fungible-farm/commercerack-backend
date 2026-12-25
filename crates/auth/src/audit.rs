//! `audit_log`: who changed what in the admin, written in the same transaction as the change, so an entry
//! exists iff the change committed. Append-only for request code (`crk_app` has no UPDATE/DELETE grant).
//! Request-level events for log shipping stay in the `audit` tracing target (docs/entra-admin.md).

use axum::extract::MatchedPath;
use axum::http::Method;
use axum::http::request::Parts;
use chrono::{DateTime, Utc};
use commercerack_core::{Error, Id, new_id};
use commercerack_db::{DbResultExt, Tx};
use serde::Serialize;

use crate::{Role, Staff};

const PREFIX: &str = "/admin/api/v1";

/// A state-changing admin request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// Method + route, e.g. `POST /orders/{id}/fulfill`.
    pub action: String,
    /// The path called, e.g. `/orders/0198…/fulfill`.
    pub subject: String,
}

impl Change {
    /// `None` for reads.
    #[must_use]
    pub fn of(parts: &Parts) -> Option<Self> {
        if matches!(parts.method, Method::GET | Method::HEAD | Method::OPTIONS) {
            return None;
        }
        let path = parts.uri.path();
        let route = parts
            .extensions
            .get::<MatchedPath>()
            .map_or(path, MatchedPath::as_str);
        Some(Self {
            action: format!("{} {}", parts.method, strip(route)),
            subject: strip(path).to_owned(),
        })
    }
}

fn strip(p: &str) -> &str {
    p.strip_prefix(PREFIX).unwrap_or(p)
}

/// Store the request's change in `tx` (nothing for reads), and name the actor for rows that keep one
/// (`inventory_adjustments.actor` defaults to `crk.actor`).
pub async fn record(tx: &mut Tx, s: &Staff) -> Result<(), Error> {
    let Some(c) = &s.change else { return Ok(()) };
    sqlx::query("SELECT set_config('crk.actor', $1, true)")
        .bind(&s.name)
        .execute(&mut **tx)
        .await
        .db()?;
    insert(tx, s, &c.action, &c.subject).await
}

/// Store a successful sign-in; `method` is `password` or `entra`.
pub async fn record_sign_in(
    tx: &mut Tx,
    shop_id: Id,
    staff_id: Id,
    method: &str,
) -> Result<(), Error> {
    let (role, name): (String, String) =
        sqlx::query_as("SELECT role, email::text FROM staff_users WHERE id = $1")
            .bind(staff_id)
            .fetch_one(&mut **tx)
            .await
            .db()?;
    let s = Staff {
        shop_id,
        actor_id: staff_id,
        role: Role::parse(&role).ok_or(Error::Unauthorized)?,
        via_api_key: false,
        name,
        change: None,
    };
    insert(tx, &s, "sign_in", method).await
}

async fn insert(tx: &mut Tx, s: &Staff, action: &str, subject: &str) -> Result<(), Error> {
    let kind = if s.via_api_key { "api_key" } else { "staff" };
    sqlx::query("INSERT INTO audit_log (id, shop_id, actor, action, subject, data) VALUES ($1, $2, $3, $4, $5, $6)")
        .bind(new_id())
        .bind(s.shop_id)
        .bind(format!("{kind}:{}", s.actor_id))
        .bind(action)
        .bind(subject)
        .bind(serde_json::json!({ "name": s.name, "role": s.role }))
        .execute(&mut **tx)
        .await
        .db()?;
    Ok(())
}

#[derive(Debug, Serialize, utoipa::ToSchema, sqlx::FromRow)]
pub struct AuditEntry {
    pub id: uuid::Uuid,
    /// `staff:<id>` or `api_key:<id>`.
    pub actor: String,
    /// Name at the time of the change; it outlives the staff row.
    pub actor_name: String,
    /// `sign_in`, or method + route such as `POST /orders/{id}/fulfill`.
    pub action: String,
    /// Path called, or the sign-in method.
    pub subject: String,
    pub created_at: DateTime<Utc>,
}

/// Newest first; `before` = last id of the previous page.
pub async fn list(tx: &mut Tx, before: Option<Id>, limit: i64) -> Result<Vec<AuditEntry>, Error> {
    sqlx::query_as(
        "SELECT id, actor, coalesce(data->>'name', '') AS actor_name, action, subject, created_at \
         FROM audit_log WHERE $1::uuid IS NULL OR id < $1 ORDER BY id DESC LIMIT $2",
    )
    .bind(before)
    .bind(limit.clamp(1, 250))
    .fetch_all(&mut **tx)
    .await
    .db()
}

#[cfg(test)]
mod tests {
    use super::Change;
    use axum::http::Request;

    #[test]
    fn only_writes_are_changes() {
        for (m, want) in [
            ("GET", None),
            ("HEAD", None),
            ("OPTIONS", None),
            ("POST", Some("POST /orders/1/cancel")),
            ("DELETE", Some("DELETE /orders/1/cancel")),
        ] {
            let (p, ()) = Request::builder()
                .method(m)
                .uri("/admin/api/v1/orders/1/cancel?x=1")
                .body(())
                .expect("req")
                .into_parts();
            let got = Change::of(&p);
            assert_eq!(got.as_ref().map(|c| c.action.as_str()), want, "{m}");
            if let Some(c) = got {
                assert_eq!(c.subject, "/orders/1/cancel");
            }
        }
    }
}
