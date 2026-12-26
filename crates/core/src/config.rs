//! Process config via figment: defaults ← `CRK_*` env. `CRK_DATABASE_URL` → `database_url`.

use std::net::SocketAddr;
use std::num::NonZeroU32;

use secrecy::SecretString;
use serde::Deserialize;

/// Zitadel event types that end a user's shop sessions by default (`CRK_OIDC_REVOKE_EVENTS`).
pub const DEFAULT_OIDC_REVOKE_EVENTS: &str = "user.deactivated,user.locked,user.removed,user.token.removed,user.refresh.token.removed,user.human.signed.out";

/// Secrets are `SecretString`: `{:?}` prints them as redacted, and there is no `Serialize`.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    pub database_url: SecretString,
    /// Connection pool limit per process. On AWS Lambda every concurrent instance has its own pool: keep
    /// it small (1–2).
    pub db_max_connections: NonZeroU32,
    /// Let `serve`, `worker` and `lambda` run with a login role that bypasses row-level security
    /// (superuser or `BYPASSRLS`). Off: they refuse to start. Dev compose and CI only. `1`/`true` or
    /// `0`/`false`.
    #[serde(deserialize_with = "flag")]
    pub allow_superuser_db: bool,
    pub bind: SocketAddr,
    /// Customer/staff session lifetime in hours.
    pub session_ttl_hours: i64,
    /// A staff session ends after this many hours without a request; 0 = only at its lifetime.
    pub staff_idle_hours: i64,
    /// Serve `/admin/api/v1`. Off on an instance that only faces shoppers.
    #[serde(deserialize_with = "flag")]
    pub serve_admin: bool,
    /// Serve `/openapi.json` and `/docs`, which runs a script from a CDN. `commercerack openapi` prints the
    /// same document.
    #[serde(deserialize_with = "flag")]
    pub serve_docs: bool,
    /// Days until a cart nobody touched is deleted; its id also stops opening the order it became, unless the
    /// customer is signed in. 0 = never.
    pub cart_ttl_days: u32,
    /// Comma-separated CORS origins for the storefront; empty → none.
    pub cors_origins: String,
    /// EventBridge bus (name or ARN) that the worker sends order events to; its rules send the emails. Empty →
    /// events are only logged and no email goes out (development).
    pub event_bus: String,
    /// AWS region of SES, for `commercerack mail`; empty → the function's own region.
    pub ses_region: String,
    /// Worker idle poll interval (outbox relay), milliseconds.
    pub worker_poll_ms: u64,
    /// Product media storage: `file://<dir>` (served at `/media/*`), `s3://bucket[/prefix]` (AWS_* env), `memory:`.
    pub media_store: String,
    /// Public URL prefix for stored media keys (CDN / bucket URL for S3).
    pub media_public_url: String,
    /// Upload size limit in bytes.
    pub media_max_bytes: usize,
    /// Thumbnail bounding box, pixels.
    pub media_thumb_px: u32,
    /// `commercerack worker` cancels open orders still unpaid after this long, releasing their stock,
    /// discount use and gift card debits (`1800`, `45s`, `30m`, `2h`; `0` disables).
    pub order_pending_ttl: String,
    /// Login attempts (staff + customer, incl. registration) per client IP per minute; 0 = unlimited.
    pub rate_login_ip_per_min: u32,
    /// Login attempts per account (shop + email) from one client IP (IPv6: /64) per minute; 0 = unlimited.
    pub rate_login_account_per_min: u32,
    /// Login attempts per account from all clients together per minute (distributed guessing); clients
    /// that logged in to the account successfully before are exempt. 0 = unlimited.
    pub rate_login_account_global_per_min: u32,
    /// Discount / gift card code attempts per client IP per minute; 0 = unlimited.
    pub rate_codes_per_min: u32,
    /// Orders one client IP may place per hour (all at once, then refilled evenly); 0 = unlimited. An unpaid
    /// order holds stock for `order_pending_ttl`.
    pub rate_checkout_ip_per_hour: u32,
    /// Payments started or captured per client IP per minute; 0 = unlimited. Each calls the provider.
    pub rate_payments_ip_per_min: u32,
    /// Carts created per client IP per minute; 0 = unlimited.
    pub rate_carts_ip_per_min: u32,
    /// `POST /webhooks/paypal` per client IP per minute; 0 = unlimited. Each is verified by calling PayPal,
    /// which delivers a refused one again.
    pub rate_paypal_webhook_ip_per_min: u32,
    /// Unpaid orders one customer (guests: one email address) may have placed within an hour; 0 = unlimited.
    pub max_unpaid_orders_per_hour: u32,
    /// A request not answered after this many seconds gets a 503 and is dropped, uploads included; 0 = never.
    pub request_timeout_secs: u64,
    /// Reverse proxies in front of the API that append to `X-Forwarded-For`. The rate-limit client IP
    /// is the N-th entry from the right (what the outermost trusted proxy saw); `0` = the TCP peer.
    pub trusted_proxy_hops: usize,
    /// OIDC issuer for customer SSO (Zitadel), e.g. `https://auth.app4.dog`; empty → `POST
    /// /storefront/api/v1/auth/oidc` is off (404). Must equal the IdP's advertised `issuer` exactly.
    pub oidc_issuer: String,
    /// Comma-separated accepted `aud` values (Zitadel project id / client ids); required with an issuer.
    pub oidc_audiences: String,
    /// Further OIDC issuers a shop may select as its own provider (comma-separated; the default issuer is
    /// always allowed). Operator-controlled on purpose: issuers are fetched server-side.
    pub oidc_issuers: String,
    /// Webhook signing keys of those issuers: `<issuer>|<key>,…` (the default issuer uses
    /// `CRK_OIDC_WEBHOOK_SIGNING_KEY`).
    pub oidc_webhook_keys: SecretString,
    /// Zitadel Actions v2 target signing key for `POST /webhooks/zitadel` (revocation events); empty → 404.
    pub oidc_webhook_signing_key: SecretString,
    /// Replay window for that webhook's `ZITADEL-Signature` timestamp, seconds; must be > 0 (each
    /// accepted delivery is also remembered for this long, so a replay inside it is dropped).
    pub oidc_webhook_tolerance_secs: i64,
    /// Comma-separated Zitadel event types that end a user's shop sessions.
    pub oidc_revoke_events: String,
    /// Staff SSO issuer (Microsoft Entra ID v2): `https://login.microsoftonline.com/<tenant id>/v2.0`;
    /// empty → `POST /admin/api/v1/auth/entra` is off (404). Customers never use it.
    pub entra_issuer: String,
    /// Comma-separated accepted `aud` (the API app registration's client id).
    pub entra_audiences: String,
    /// Optional `<group object id>=<owner|admin|staff>,…`; app roles `Commerce.*` take precedence.
    pub entra_group_roles: String,
    /// Lifetime of Entra staff sessions, hours (short: Entra group removal applies at next sign-in).
    pub entra_session_ttl_hours: i64,
}

/// A boolean env flag: `true`/`false` or `1`/`0` (figment reads `1` as a number).
fn flag<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Flag {
        Bool(bool),
        Num(u64),
        Text(String),
    }
    match Flag::deserialize(d)? {
        Flag::Bool(b) => Ok(b),
        Flag::Num(0) => Ok(false),
        Flag::Num(1) => Ok(true),
        Flag::Text(t) if t.eq_ignore_ascii_case("true") => Ok(true),
        Flag::Text(t) if t.eq_ignore_ascii_case("false") => Ok(false),
        _ => Err(serde::de::Error::custom("expected 1, 0, true or false")),
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            database_url: "postgres://postgres@localhost/commercerack".into(),
            db_max_connections: const { NonZeroU32::new(20).unwrap() },
            allow_superuser_db: false,
            bind: SocketAddr::from(([0, 0, 0, 0], 8080)),
            session_ttl_hours: 24 * 30,
            staff_idle_hours: 12,
            serve_admin: true,
            serve_docs: false,
            cart_ttl_days: 90,
            cors_origins: String::new(),
            event_bus: String::new(),
            ses_region: String::new(),
            worker_poll_ms: 1000,
            media_store: "file://./var/media".into(),
            media_public_url: "/media".into(),
            media_max_bytes: 10 * 1024 * 1024,
            media_thumb_px: 400,
            order_pending_ttl: "30m".into(),
            rate_login_ip_per_min: 30,
            rate_login_account_per_min: 10,
            rate_login_account_global_per_min: 100,
            rate_codes_per_min: 20,
            rate_checkout_ip_per_hour: 30,
            rate_payments_ip_per_min: 30,
            rate_carts_ip_per_min: 60,
            rate_paypal_webhook_ip_per_min: 120,
            max_unpaid_orders_per_hour: 5,
            request_timeout_secs: 60,
            trusted_proxy_hops: 0,
            oidc_issuer: String::new(),
            oidc_audiences: String::new(),
            oidc_issuers: String::new(),
            oidc_webhook_keys: SecretString::default(),
            oidc_webhook_signing_key: SecretString::default(),
            oidc_webhook_tolerance_secs: 300,
            oidc_revoke_events: DEFAULT_OIDC_REVOKE_EVENTS.into(),
            entra_issuer: String::new(),
            entra_audiences: String::new(),
            entra_group_roles: String::new(),
            entra_session_ttl_hours: 8,
        }
    }
}

impl Config {
    pub fn load() -> Result<Self, Box<figment::Error>> {
        use figment::providers::Env;
        if std::env::var_os("CRK_TRUST_FORWARDED_FOR").is_some() {
            // removed (review round 2 F2): leftmost X-Forwarded-For is client-controlled
            return Err(Box::new(figment::Error::from(
                "CRK_TRUST_FORWARDED_FOR was removed: set CRK_TRUSTED_PROXY_HOPS (number of proxies \
                 in front of the API that append to X-Forwarded-For, e.g. 1 behind one nginx)"
                    .to_owned(),
            )));
        }
        let cfg: Self = figment::Figment::from(Env::prefixed("CRK_"))
            .extract()
            .map_err(Box::new)?;
        if cfg.oidc_webhook_tolerance_secs <= 0 {
            // review (qwen4 critical 3): without a window a captured signed revocation replays forever
            return Err(Box::new(figment::Error::from(format!(
                "CRK_OIDC_WEBHOOK_TOLERANCE_SECS must be > 0 (got {}): it bounds how long a signed \
                 Zitadel webhook stays valid; the default is 300",
                cfg.oidc_webhook_tolerance_secs
            ))));
        }
        Ok(cfg)
    }
}

#[cfg(test)]
mod tests {
    use super::Config;

    #[test]
    #[allow(clippy::result_large_err)] // figment::Jail closures return figment::Error
    fn pool_size_defaults_to_20_and_rejects_zero() {
        figment::Jail::expect_with(|jail| {
            jail.clear_env();
            assert_eq!(
                Config::load().expect("defaults").db_max_connections.get(),
                20
            );
            jail.set_env("CRK_DB_MAX_CONNECTIONS", "2");
            assert_eq!(Config::load().expect("env").db_max_connections.get(), 2);
            jail.set_env("CRK_DB_MAX_CONNECTIONS", "0");
            assert!(Config::load().is_err(), "a pool of 0 could never connect");
            Ok(())
        });
    }

    #[test]
    #[allow(clippy::result_large_err)] // figment::Jail closures return figment::Error
    fn secrets_are_read_but_not_printed() {
        use secrecy::ExposeSecret;
        figment::Jail::expect_with(|jail| {
            jail.clear_env();
            jail.set_env("CRK_DATABASE_URL", "postgres://u:hunter2@h/d");
            jail.set_env("CRK_OIDC_WEBHOOK_KEYS", "https://a|hunter2");
            jail.set_env("CRK_OIDC_WEBHOOK_SIGNING_KEY", "hunter2");
            let c = Config::load().expect("env");
            assert_eq!(c.database_url.expose_secret(), "postgres://u:hunter2@h/d");
            assert_eq!(c.oidc_webhook_signing_key.expose_secret(), "hunter2");
            assert!(!format!("{c:?}").contains("hunter2"), "{c:?}");
            Ok(())
        });
    }

    #[test]
    #[allow(clippy::result_large_err)] // figment::Jail closures return figment::Error
    fn webhook_tolerance_defaults_to_300_and_rejects_zero() {
        figment::Jail::expect_with(|jail| {
            jail.clear_env();
            assert_eq!(
                Config::load()
                    .expect("defaults")
                    .oidc_webhook_tolerance_secs,
                300
            );
            for off in ["0", "-5"] {
                jail.set_env("CRK_OIDC_WEBHOOK_TOLERANCE_SECS", off);
                let e = Config::load()
                    .expect_err("a replay window is required")
                    .to_string();
                assert!(e.contains("CRK_OIDC_WEBHOOK_TOLERANCE_SECS"), "{e}");
            }
            Ok(())
        });
    }

    #[test]
    #[allow(clippy::result_large_err)] // figment::Jail closures return figment::Error
    fn superuser_db_is_refused_unless_opted_out() {
        figment::Jail::expect_with(|jail| {
            jail.clear_env();
            assert!(!Config::load().expect("defaults").allow_superuser_db);
            for on in ["1", "true"] {
                jail.set_env("CRK_ALLOW_SUPERUSER_DB", on);
                assert!(Config::load().expect(on).allow_superuser_db, "{on}");
            }
            for off in ["0", "false"] {
                jail.set_env("CRK_ALLOW_SUPERUSER_DB", off);
                assert!(!Config::load().expect(off).allow_superuser_db, "{off}");
            }
            for bad in ["2", "yes"] {
                jail.set_env("CRK_ALLOW_SUPERUSER_DB", bad);
                assert!(Config::load().is_err(), "{bad} is not a flag");
            }
            Ok(())
        });
    }
}
