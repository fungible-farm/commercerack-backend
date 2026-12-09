//! `commercerack-payments` HTTP service. Config: see `config.rs` / docs/payments.md.

use std::sync::Arc;

use commercerack_payments::config::Config;
use commercerack_payments::http::{AppState, router};
use commercerack_payments::store::{MemStore, PgStore};
use commercerack_payments::stripe_client;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .json()
        .init();
    let cfg = Config::from_env()?;
    if cfg.stripe_secret_key.is_empty() || cfg.stripe_webhook_secret.is_empty() {
        return Err("STRIPE_SECRET_KEY and STRIPE_WEBHOOK_SECRET are required".into());
    }
    if cfg.stripe_secret_key.starts_with("sk_live_") {
        tracing::warn!("live Stripe key in use");
    }
    let stripe = stripe_client(&cfg)?;
    let listener = tokio::net::TcpListener::bind(cfg.payments_bind).await?;
    tracing::info!(addr = %cfg.payments_bind, "listening");
    let shutdown = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    if let Some(url) = cfg.database_url.clone() {
        let store = PgStore::new(sqlx::PgPool::connect(&url).await?);
        store.migrate().await?;
        let app = router(Arc::new(AppState { cfg, stripe, store }));
        axum::serve(listener, app)
            .with_graceful_shutdown(shutdown)
            .await?;
    } else {
        tracing::warn!("DATABASE_URL unset: in-memory store, dev only");
        let app = router(Arc::new(AppState {
            cfg,
            stripe,
            store: MemStore::default(),
        }));
        axum::serve(listener, app)
            .with_graceful_shutdown(shutdown)
            .await?;
    }
    Ok(())
}
