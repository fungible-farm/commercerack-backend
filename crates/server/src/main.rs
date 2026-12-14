//! `commercerack` binary. Config: `CRK_*` env (see commercerack_core::config).
//!
//! ```text
//! commercerack migrate
//! commercerack bootstrap --handle demo --name "Demo" --domain localhost --owner-email me@x.test   # CRK_OWNER_PASSWORD
//! commercerack serve
//! commercerack openapi > openapi.json
//! ```

use std::sync::Arc;

use anyhow::Context;
use clap::{Parser, Subcommand};
use commercerack_api::bootstrap::{NewShop, create_shop};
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
    match cli.cmd {
        Cmd::Migrate | Cmd::Openapi => Ok(()),
        Cmd::Bootstrap {
            handle,
            name,
            domain,
            owner_email,
            owner_password,
            currency,
        } => {
            let id = create_shop(
                &pool,
                &NewShop {
                    handle: &handle,
                    name: &name,
                    currency: parse_currency(&currency)?,
                    domain: &domain,
                    owner_email: &owner_email,
                    owner_password: &owner_password,
                },
            )
            .await?;
            println!("{id}");
            Ok(())
        }
        Cmd::Serve => {
            let listener = tokio::net::TcpListener::bind(cfg.bind).await?;
            tracing::info!(addr = %cfg.bind, "listening");
            let payments = payments(&pool)?;
            let state = AppState {
                pool,
                cfg: Arc::new(cfg),
            };
            axum::serve(listener, app_with(state, payments))
                .with_graceful_shutdown(async {
                    let _ = tokio::signal::ctrl_c().await;
                })
                .await?;
            Ok(())
        }
    }
}

/// Stripe payments are optional: without `STRIPE_SECRET_KEY` the server runs without them.
fn payments(pool: &sqlx::PgPool) -> anyhow::Result<Option<commercerack_payments::PaymentsState>> {
    let cfg = commercerack_payments::Config::from_env().context("payments config")?;
    if cfg.stripe_secret_key.is_empty() {
        tracing::warn!("STRIPE_SECRET_KEY unset: payments routes not mounted");
        return Ok(None);
    }
    if cfg.stripe_webhook_secret.is_empty() {
        anyhow::bail!("STRIPE_WEBHOOK_SECRET is required when STRIPE_SECRET_KEY is set");
    }
    Ok(Some(commercerack_payments::PaymentsState::new(
        pool.clone(),
        cfg,
    )?))
}
