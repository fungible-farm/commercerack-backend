//! `commercerack` binary. Config: `CRK_*` env (see commercerack_core::config).
//!
//! ```text
//! commercerack migrate
//! commercerack bootstrap --handle demo --name "Demo" --domain localhost --owner-email me@x.test   # CRK_OWNER_PASSWORD
//! commercerack bootstrap … --if-missing   # idempotent: existing handle → its id, no changes
//! commercerack serve
//! commercerack worker    # outbox relay + email jobs (CRK_SMTP_URL, CRK_MAIL_FROM) + unpaid-order expiry (CRK_ORDER_PENDING_TTL)
//! commercerack openapi > openapi.json
//! ```

use anyhow::Context;
use clap::{Parser, Subcommand};
use commercerack_api::bootstrap::{NewShop, create_shop, ensure_shop};
use commercerack_api::{AppState, app_with};
use commercerack_core::config::Config;
use commercerack_core::money::parse_currency;
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(name = "commercerack", version, about = "Headless commerce server")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Apply database migrations, then serve HTTP.
    Serve,
    /// Apply database migrations, then run the background worker (outbox relay + emails).
    Worker,
    /// Apply database migrations and exit.
    Migrate,
    /// Create a shop with owner account, primary domain and default location.
    Bootstrap {
        #[arg(long)]
        handle: String,
        #[arg(long)]
        name: String,
        #[arg(long)]
        domain: String,
        #[arg(long)]
        owner_email: String,
        #[arg(long, env = "CRK_OWNER_PASSWORD", hide_env_values = true)]
        owner_password: String,
        #[arg(long, default_value = "USD")]
        currency: String,
        /// Succeed without changes when a shop with this handle exists (prints its id).
        #[arg(long)]
        if_missing: bool,
    },
    /// Print the OpenAPI document (no database needed).
    Openapi,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .json()
        .init();
    let cli = Cli::parse();
    if let Cmd::Openapi = cli.cmd {
        println!("{}", commercerack_api::openapi().to_pretty_json()?);
        return Ok(());
    }
    let cfg = Config::load().context("config")?;
    let pool = commercerack_db::connect(&cfg.database_url)
        .await
        .context("connect database")?;
    commercerack_db::MIGRATOR
        .run(&pool)
        .await
        .context("migrate")?;
    // data rewrites that need Rust logic; each runs once (data_migrations)
    let n = commercerack_discount::repo::backfill_once_keys(&pool)
        .await
        .context("backfill discount once_key")?;
    if n > 0 {
        tracing::info!(
            rewritten = n,
            "discount once_key backfill (review round 4 F6)"
        );
    }
    match cli.cmd {
        Cmd::Migrate | Cmd::Openapi => Ok(()),
        Cmd::Bootstrap {
            handle,
            name,
            domain,
            owner_email,
            owner_password,
            currency,
            if_missing,
        } => {
            let shop = NewShop {
                handle: &handle,
                name: &name,
                currency: parse_currency(&currency)?,
                domain: &domain,
                owner_email: &owner_email,
                owner_password: &owner_password,
            };
            let id = if if_missing {
                let (id, created) = ensure_shop(&pool, &shop).await?;
                if !created {
                    tracing::info!(%id, handle, "shop exists; bootstrap skipped");
                }
                id
            } else {
                create_shop(&pool, &shop).await?
            };
            println!("{id}");
            Ok(())
        }
        Cmd::Worker => {
            let mailer = commercerack_notify::Mailer::from_url(&cfg.smtp_url, &cfg.mail_from)
                .context("mail config (CRK_SMTP_URL, CRK_MAIL_FROM)")?;
            let ttl = commercerack_core::duration::parse_duration(&cfg.order_pending_ttl)
                .map_err(anyhow::Error::msg)
                .context("CRK_ORDER_PENDING_TTL")?;
            tracing::info!(
                poll_ms = cfg.worker_poll_ms,
                order_pending_ttl_s = ttl.as_secs(),
                "worker started"
            );
            commercerack_jobs::run(
                pool,
                mailer,
                std::time::Duration::from_millis(cfg.worker_poll_ms),
                commercerack_jobs::Sweeps {
                    pending_ttl: Some(ttl),
                    stripe: payments_config()?,
                },
                shutdown(),
            )
            .await?;
            Ok(())
        }
        Cmd::Serve => {
            let listener = tokio::net::TcpListener::bind(cfg.bind).await?;
            tracing::info!(addr = %cfg.bind, "listening");
            let payments = payments(&pool)?;
            let (oidc, entra) = sso(&cfg)?;
            let state = AppState::new(pool, cfg)
                .context("media store (CRK_MEDIA_STORE)")?
                .with_oidc(oidc)
                .with_entra(entra);
            // ConnectInfo: client IP for rate limits (or X-Forwarded-For with CRK_TRUSTED_PROXY_HOPS)
            axum::serve(
                listener,
                app_with(state, payments)
                    .into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .with_graceful_shutdown(shutdown())
            .await?;
            Ok(())
        }
    }
}

/// Stripe settings when `STRIPE_SECRET_KEY` is set (payments are optional).
fn payments_config() -> anyhow::Result<Option<commercerack_payments::Config>> {
    let cfg = commercerack_payments::Config::from_env().context("payments config")?;
    if cfg.stripe_secret_key.is_empty() {
        tracing::warn!("STRIPE_SECRET_KEY unset: Stripe payments disabled");
        return Ok(None);
    }
    Ok(Some(cfg))
}

/// Stripe payments are optional: without `STRIPE_SECRET_KEY` the server runs without them.
fn payments(pool: &sqlx::PgPool) -> anyhow::Result<Option<commercerack_payments::PaymentsState>> {
    let Some(cfg) = payments_config()? else {
        return Ok(None);
    };
    if cfg.stripe_webhook_secret.is_empty() {
        anyhow::bail!("STRIPE_WEBHOOK_SECRET is required when STRIPE_SECRET_KEY is set");
    }
    Ok(Some(commercerack_payments::PaymentsState::new(
        pool.clone(),
        cfg,
    )?))
}

/// Ctrl-C or SIGTERM (`docker stop`).
async fn shutdown() {
    let term = async {
        #[cfg(unix)]
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            s.recv().await;
            return;
        }
        std::future::pending::<()>().await;
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        () = term => {}
    }
}

/// Customer SSO (Zitadel, `CRK_OIDC_*`) and staff SSO (Entra ID, `CRK_ENTRA_*`); each off when its issuer is unset.
fn sso(
    cfg: &Config,
) -> anyhow::Result<(
    Option<commercerack_auth::oidc::Verifier>,
    Option<commercerack_auth::entra::Entra>,
)> {
    let oidc =
        commercerack_auth::oidc::OidcConfig::from_parts(&cfg.oidc_issuer, &cfg.oidc_audiences)
            .context("CRK_OIDC_ISSUER / CRK_OIDC_AUDIENCES")?
            .map(commercerack_auth::oidc::Verifier::new)
            .transpose()
            .context("oidc verifier")?;
    let entra = commercerack_auth::entra::Entra::from_parts(
        &cfg.entra_issuer,
        &cfg.entra_audiences,
        &cfg.entra_group_roles,
    )
    .context("CRK_ENTRA_ISSUER / CRK_ENTRA_AUDIENCES / CRK_ENTRA_GROUP_ROLES")?;
    Ok((oidc, entra))
}
