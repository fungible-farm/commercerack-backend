//! `commercerack` binary. Config: `CRK_*` env (see commercerack_core::config).
//!
//! ```text
//! commercerack migrate
//! commercerack bootstrap --handle demo --name "Demo" --domain localhost --owner-email me@x.test   # CRK_OWNER_PASSWORD
//! commercerack bootstrap … --if-missing   # idempotent: existing handle → its id, no changes
//! commercerack serve
//! commercerack mail-from --shop demo --from orders@demo.example   # sender of the shop's emails; prints its SES tenant
//! commercerack worker    # outbox relay to EventBridge (CRK_EVENT_BUS) + unpaid-order expiry (CRK_ORDER_PENDING_TTL)
//! commercerack worker --once   # one pass of the same work, then exit (cron, scale-to-zero)
//! commercerack lambda    # AWS Lambda: HTTP API + scheduled worker passes; default command on Lambda
//! commercerack mail      # AWS Lambda: order events from SQS → customer emails through SES (CRK_LAMBDA_COMMAND=mail)
//! commercerack openapi > openapi.json
//! ```

mod http;
#[cfg(feature = "lambda")]
mod lambda;
#[cfg(feature = "ssm")]
mod secrets;

use anyhow::Context;
use clap::{Parser, Subcommand};
use commercerack_api::bootstrap::{NewShop, create_shop, ensure_shop};
use commercerack_api::{AppState, app_with};
use commercerack_core::config::Config;
use commercerack_core::money::parse_currency;
use secrecy::ExposeSecret;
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
    /// Apply database migrations, then run the background worker (outbox relay, sweeps).
    Worker {
        /// Do one bounded pass and exit; non-zero when a step failed.
        #[arg(long)]
        once: bool,
    },
    /// Serve AWS Lambda invocations: API Gateway HTTP API requests, and a worker pass for the payload
    /// `{"task":"worker"}`. Does NOT migrate: run `migrate` in the deploy first.
    #[cfg(feature = "lambda")]
    Lambda,
    /// Serve AWS Lambda invocations of the email queue: SQS messages that hold order events from EventBridge.
    /// Does NOT migrate.
    #[cfg(feature = "lambda")]
    Mail,
    /// Set (or clear) the address a shop's customer emails come from. Its domain must be an identity of the
    /// shop's SES tenant, whose name this prints.
    MailFrom {
        /// Handle of the shop.
        #[arg(long)]
        shop: String,
        /// Empty: the shop sends no email.
        #[arg(long)]
        from: String,
    },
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

/// The command line. On Lambda without arguments, `CRK_LAMBDA_COMMAND` names the command.
fn cli() -> Cli {
    let args = std::env::args_os().collect();
    #[cfg(feature = "lambda")]
    let args = {
        let on_lambda = std::env::var_os("AWS_LAMBDA_RUNTIME_API").is_some();
        let command = std::env::var("CRK_LAMBDA_COMMAND").unwrap_or_else(|_| "lambda".into());
        lambda::args(args, on_lambda, &command)
    };
    Cli::parse_from::<Vec<_>, _>(args)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .json()
        .init();
    let cli = cli();
    if let Cmd::Openapi = cli.cmd {
        println!("{}", commercerack_api::openapi().to_pretty_json()?);
        return Ok(());
    }
    // before anything reads the settings; replaces this process when there was something to resolve
    #[cfg(feature = "ssm")]
    secrets::resolve_ssm_references().await?;
    #[cfg(not(feature = "ssm"))]
    if let Some((name, _)) = std::env::vars().find(|(_, v)| v.starts_with("ssm:")) {
        anyhow::bail!(
            "{name} is an ssm: reference, and this binary was built without the `ssm` feature"
        );
    }
    let cfg = Config::load().context("config")?;
    let pool = commercerack_db::connect(cfg.database_url.expose_secret(), cfg.db_max_connections)
        .await
        .context("connect database")?;
    // `migrate`, `bootstrap` and `mail-from` may run as an owner
    if !matches!(
        cli.cmd,
        Cmd::Migrate | Cmd::Bootstrap { .. } | Cmd::MailFrom { .. }
    ) {
        refuse_rls_bypass(&pool, cfg.allow_superuser_db).await?;
    }
    #[cfg(feature = "lambda")]
    match cli.cmd {
        Cmd::Lambda => return Box::pin(serve_lambda(pool, cfg)).await,
        Cmd::Mail => return serve_mail(pool, &cfg).await,
        _ => {}
    }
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
        #[cfg(feature = "lambda")]
        Cmd::Lambda | Cmd::Mail => Ok(()),
        Cmd::Migrate | Cmd::Openapi => Ok(()),
        Cmd::MailFrom { shop, from } => {
            let id = commercerack_api::bootstrap::set_mail_from(&pool, &shop, &from).await?;
            println!("{}", commercerack_notify::mailer::tenant(id));
            Ok(())
        }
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
        Cmd::Worker { once } => worker(pool, &cfg, once).await,
        Cmd::Serve => {
            let listener = std::net::TcpListener::bind(cfg.bind)?;
            tracing::info!(addr = %cfg.bind, "listening");
            // ConnectInfo: client IP for rate limits (or X-Forwarded-For with CRK_TRUSTED_PROXY_HOPS)
            http::serve(listener, router(pool, cfg)?, http::HEADERS, shutdown()).await?;
            Ok(())
        }
    }
}

async fn worker(pool: sqlx::PgPool, cfg: &Config, once: bool) -> anyhow::Result<()> {
    let (bus, sweeps) = worker_parts(cfg).await?;
    if once {
        return pass(&pool, &bus, &sweeps).await;
    }
    tracing::info!(
        poll_ms = cfg.worker_poll_ms,
        order_pending_ttl_s = sweeps.pending_ttl.map(|t| t.as_secs()),
        "worker started"
    );
    let idle = std::time::Duration::from_millis(cfg.worker_poll_ms);
    commercerack_jobs::run(pool, bus, idle, sweeps, shutdown()).await?;
    Ok(())
}

/// Long-running commands stop when their login skips row-level security (superuser or `BYPASSRLS`): every
/// query outside `tenant_tx` would see all shops. `CRK_ALLOW_SUPERUSER_DB=1` (local development) only warns.
/// `migrate` and `bootstrap` may run as an owner or superuser.
async fn refuse_rls_bypass(pool: &sqlx::PgPool, allowed: bool) -> anyhow::Result<()> {
    if !commercerack_db::login_bypasses_rls(pool)
        .await
        .context("check database login role")?
    {
        return Ok(());
    }
    let role: String = sqlx::query_scalar("SELECT session_user::text")
        .fetch_one(pool)
        .await
        .context("read database login role")?;
    if allowed {
        tracing::warn!(
            role,
            "database login is a superuser or BYPASSRLS role; allowed by CRK_ALLOW_SUPERUSER_DB"
        );
        return Ok(());
    }
    anyhow::bail!(
        "database login role \"{role}\" is a superuser or has BYPASSRLS, so row-level security would not \
         isolate shops outside tenant transactions. Log in as a non-superuser member of crk_app, crk_relay and \
         crk_platform (docs/deploy.md), or set CRK_ALLOW_SUPERUSER_DB=1 for local development only"
    )
}

#[cfg(feature = "lambda")]
/// `lambda`. No migrations here: instances start concurrently, and would add their latency to cold starts.
async fn serve_lambda(pool: sqlx::PgPool, cfg: Config) -> anyhow::Result<()> {
    let (bus, sweeps) = worker_parts(&cfg).await?;
    let secret = std::env::var("CRK_EDGE_SECRET").unwrap_or_default();
    let deps = std::sync::Arc::new((pool.clone(), bus, sweeps));
    let pass = move || {
        let deps = deps.clone();
        async move { pass(&deps.0, &deps.1, &deps.2).await }
    };
    let router = lambda::behind_edge(router(pool, cfg)?, &secret, pass.clone())?;
    lambda::run(router, pass).await
}

/// The whole HTTP API, for `serve` and `lambda`.
fn router(pool: sqlx::PgPool, cfg: Config) -> anyhow::Result<axum::Router> {
    let payments = payments(&pool)?;
    let (oidc, entra) = sso(&cfg)?;
    let state = AppState::new(pool, cfg)
        .context("media store (CRK_MEDIA_STORE)")?
        .with_oidc(oidc)
        .with_entra(entra);
    Ok(app_with(state, payments))
}

#[cfg(feature = "lambda")]
/// `mail`: one invocation per batch of the email queue.
async fn serve_mail(pool: sqlx::PgPool, cfg: &Config) -> anyhow::Result<()> {
    let region = Some(cfg.ses_region.clone()).filter(|r| !r.is_empty());
    let mailer = commercerack_notify::Mailer::new(aws_sdk_sesv2::Client::new(&aws(region).await));
    lambda::run_mail(move |d: commercerack_jobs::Detail| {
        let (pool, mailer) = (pool.clone(), mailer.clone());
        async move {
            let done =
                commercerack_jobs::mail::deliver(&pool, &mailer, d.shop_id, d.event_id).await?;
            tracing::info!(event = %d.event_id, shop = %d.shop_id, topic = d.topic, ?done, "email");
            Ok(())
        }
    })
    .await
}

/// AWS settings from the environment, with rustls on ring like the rest of the binary.
async fn aws(region: Option<String>) -> aws_config::SdkConfig {
    use aws_smithy_http_client::tls::{Provider, rustls_provider::CryptoMode};
    let https = aws_smithy_http_client::Builder::new()
        .tls_provider(Provider::Rustls(CryptoMode::Ring))
        .build_https();
    let timeouts = aws_config::timeout::TimeoutConfig::builder()
        .operation_timeout(std::time::Duration::from_secs(10)) // retries included
        .build();
    let mut loader = aws_config::from_env()
        .http_client(https)
        .timeout_config(timeouts);
    if let Some(r) = region {
        loader = loader.region(aws_config::Region::new(r));
    }
    loader.load().await
}

/// Event bus and sweep settings, for `worker` and `lambda`.
async fn worker_parts(
    cfg: &Config,
) -> anyhow::Result<(commercerack_jobs::Bus, commercerack_jobs::Sweeps)> {
    if std::env::var_os("CRK_SMTP_URL").is_some() {
        tracing::warn!("CRK_SMTP_URL is no longer used: emails go out through CRK_EVENT_BUS");
    }
    let bus = if cfg.event_bus.is_empty() {
        tracing::warn!("CRK_EVENT_BUS unset: order events are only logged, no email goes out");
        commercerack_jobs::Bus::Log
    } else {
        commercerack_jobs::Bus::EventBridge {
            client: aws_sdk_eventbridge::Client::new(&aws(None).await),
            name: cfg.event_bus.clone(),
        }
    };
    let ttl = commercerack_core::duration::parse_duration(&cfg.order_pending_ttl)
        .map_err(anyhow::Error::msg)
        .context("CRK_ORDER_PENDING_TTL")?;
    let sweeps = commercerack_jobs::Sweeps {
        pending_ttl: Some(ttl),
        cart_ttl_days: cfg.cart_ttl_days,
        payments: payments_config()?,
    };
    Ok((bus, sweeps))
}

/// One worker pass (`worker --once`, or a scheduled Lambda invocation).
async fn pass(
    pool: &sqlx::PgPool,
    bus: &commercerack_jobs::Bus,
    sweeps: &commercerack_jobs::Sweeps,
) -> anyhow::Result<()> {
    let report = commercerack_jobs::run_once(pool, bus, sweeps).await?;
    tracing::info!(?report, "worker pass");
    Ok(())
}

/// Payment settings when Stripe (`STRIPE_SECRET_KEY`) or PayPal (`PAYPAL_CLIENT_ID` + secret) is set; both
/// are optional and work without the other.
fn payments_config() -> anyhow::Result<Option<commercerack_payments::Config>> {
    let cfg = commercerack_payments::Config::from_env().context("payments config")?;
    if !cfg.stripe_enabled() {
        tracing::warn!("STRIPE_SECRET_KEY unset: Stripe payments disabled");
    }
    if !cfg.paypal_enabled() {
        tracing::warn!("PAYPAL_CLIENT_ID unset: PayPal payments disabled");
    }
    Ok((cfg.stripe_enabled() || cfg.paypal_enabled()).then_some(cfg))
}

/// Payment routes, when a provider is configured.
fn payments(pool: &sqlx::PgPool) -> anyhow::Result<Option<commercerack_payments::PaymentsState>> {
    commercerack_payments::Config::from_env()
        .context("payments config")?
        .validate()
        .map_err(anyhow::Error::msg)?;
    let Some(cfg) = payments_config()? else {
        return Ok(None);
    };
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
