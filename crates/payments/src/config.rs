//! Env config via figment. Keys are read verbatim (lowercased) from the environment.

use std::net::SocketAddr;

use figment::Figment;
use figment::providers::{Env, Serialized};

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct Config {
    /// `sk_test_…` / `rk_test_…`. 🚩 never commit; inject via env/secret store.
    pub stripe_secret_key: String,
    /// `pk_test_…`, exposed to the browser by `GET /v1/payments/config`.
    pub stripe_publishable_key: String,
    /// `whsec_…` from the dashboard webhook endpoint or `stripe listen`.
    pub stripe_webhook_secret: String,
    /// Override API base, e.g. `http://localhost:12111` for stripe-mock.
    pub stripe_api_base: Option<String>,
    /// ISO currency, lowercase. ⚠️ must be a 2-decimal currency (see `PgStore::quote`).
    pub payments_currency: String,
    /// `automatic` (charge now → ZPAY 001) or `manual` (authorize → 199, capture later → 002).
    pub payments_capture: String,
    pub payments_bind: SocketAddr,
    /// `postgres://…`; unset → in-memory store (dev only).
    pub database_url: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            stripe_secret_key: String::new(),
            stripe_publishable_key: String::new(),
            stripe_webhook_secret: String::new(),
            stripe_api_base: None,
            payments_currency: "usd".into(),
            payments_capture: "automatic".into(),
            payments_bind: SocketAddr::from(([0, 0, 0, 0], 8080)),
            database_url: None,
        }
    }
}

impl Config {
    /// # Errors
    /// Malformed env values.
    pub fn from_env() -> Result<Self, Box<figment::Error>> {
        Figment::from(Serialized::defaults(Config::default()))
            .merge(Env::raw().only(&[
                "stripe_secret_key",
                "stripe_publishable_key",
                "stripe_webhook_secret",
                "stripe_api_base",
                "payments_currency",
                "payments_capture",
                "payments_bind",
                "database_url",
            ]))
            .extract()
            .map_err(Box::new)
    }
}
