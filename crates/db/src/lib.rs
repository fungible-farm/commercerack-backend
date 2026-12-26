//! commercerack-db: pool, the single migration set, and tenant-scoped transactions.
//! 🤓 all workspace migrations live in crates/db/migrations (sqlx keeps one `_sqlx_migrations`).

use std::num::NonZeroU32;
use std::time::Duration;

use commercerack_core::{Error, Id};
use sqlx::postgres::PgPoolOptions;
use sqlx::{PgPool, Postgres, Transaction};

pub use sqlx;

pub type Tx = Transaction<'static, Postgres>;

pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// Longest wait for a free connection. Leaves room for a scale-to-zero Postgres to wake up.
const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(10);

/// Pool of at most `max_connections` (`CRK_DB_MAX_CONNECTIONS`).
pub async fn connect(url: &str, max_connections: NonZeroU32) -> Result<PgPool, sqlx::Error> {
    PgPoolOptions::new()
        .max_connections(max_connections.get())
        .acquire_timeout(ACQUIRE_TIMEOUT)
        .connect(url)
        .await
}

/// Begin a tx where RLS restricts every tenant table to `shop_id`.
/// The role `crk_app` drops owner/superuser RLS bypass; the login role must be a member of crk_app.
///
/// The tx also gets its limits here, not at connect time, so they work behind a transaction pooler: a
/// statement ends after 15 s, a wait for a lock after 5 s, and a tx its client forgot after 30 s.
pub async fn tenant_tx(pool: &PgPool, shop_id: Id) -> Result<Tx, sqlx::Error> {
    let mut tx = pool.begin().await?;
    // one round trip; `true` = until the end of the tx, like SET LOCAL
    sqlx::query(
        "SELECT set_config('role', 'crk_app', true), set_config('app.shop_id', $1, true), \
         set_config('statement_timeout', '15s', true), set_config('lock_timeout', '5s', true), \
         set_config('idle_in_transaction_session_timeout', '30s', true)",
    )
    .bind(shop_id.to_string())
    .execute(&mut *tx)
    .await?;
    Ok(tx)
}

/// Whether this connection's login role (`session_user`, not a `SET ROLE` target) skips row-level
/// security: a superuser or a `BYPASSRLS` role. `tenant_tx` drops to `crk_app`, but every query outside
/// it (sessions, relay, sweeps) would then read all tenants, so `serve`/`worker`/`lambda` refuse such a
/// login unless `CRK_ALLOW_SUPERUSER_DB` is set.
pub async fn login_bypasses_rls<'e>(db: impl sqlx::PgExecutor<'e>) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT rolsuper OR rolbypassrls FROM pg_roles WHERE rolname = session_user")
        .fetch_one(db)
        .await
}

#[allow(clippy::needless_pass_by_value)] // used as `map_err(map_err)`
/// Map sqlx errors onto domain errors (unique → Conflict, FK/check → Invalid).
#[must_use]
pub fn map_err(e: sqlx::Error) -> Error {
    match &e {
        sqlx::Error::RowNotFound => Error::NotFound,
        sqlx::Error::Database(d) => match d.code().as_deref() {
            Some("23505") => {
                tracing::debug!(constraint = ?d.constraint(), "unique violation");
                // only a fixed, human message per known constraint; never the constraint name itself
                Error::conflict(match d.constraint() {
                    Some("variants_shop_sku") => "another product has this SKU",
                    _ => "already exists",
                })
            }
            Some("23503") => {
                tracing::debug!(constraint = ?d.constraint(), "fk violation");
                Error::invalid("invalid reference")
            }
            // 🚩 never echo d.message(): it carries table/column/constraint names
            Some("23514" | "22P02" | "23502" | "22003") => {
                Error::invalid("value rejected by database constraints")
            }
            // statement or lock timeout, deadlock, serialization failure: the tx is undone
            Some("57014" | "55P03" | "40P01" | "40001") => {
                tracing::warn!(error = %e, "database busy");
                Error::Busy
            }
            _ => Error::Internal(e.to_string()),
        },
        sqlx::Error::PoolTimedOut => {
            tracing::warn!("no free database connection");
            Error::Busy
        }
        _ => Error::Internal(e.to_string()),
    }
}

/// `?`-friendly: `query.fetch_one(&mut *tx).await.db()?`.
pub trait DbResultExt<T> {
    fn db(self) -> Result<T, Error>;
}

impl<T> DbResultExt<T> for Result<T, sqlx::Error> {
    fn db(self) -> Result<T, Error> {
        self.map_err(map_err)
    }
}
