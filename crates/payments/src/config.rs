//! Stripe settings, read from env by `from_env` (or built by the server).
//! 🤓 kept separate from commercerack_core::config so a shop without Stripe keys still boots.

use figment::Figment;
use figment::providers::{Env, Serialized};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct Config {
    /// `sk_test_…` / `rk_test_…`. 🚩 never commit; inject via env / secret store.
    pub stripe_secret_key: String,
    /// `pk_test_…`, exposed to the browser by `GET …/payments/config`.
    pub stripe_publishable_key: String,
    /// `whsec_…` from the dashboard webhook endpoint or `stripe listen`.
    pub stripe_webhook_secret: String,
    /// Override API base, e.g. `http://localhost:12111` for stripe-mock.
    pub stripe_api_base: Option<String>,
    /// `manual` = authorize now, capture later; anything else = automatic capture.
    pub payments_capture: Option<String>,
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
                "payments_capture",
            ]))
            .extract()
            .map_err(Box::new)
    }

    #[must_use]
    pub fn manual_capture(&self) -> bool {
        self.payments_capture.as_deref() == Some("manual")
    }
}
