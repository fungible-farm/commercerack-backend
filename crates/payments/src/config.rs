//! Stripe settings, read from env by `from_env` (or built by the server).
//! 🤓 kept separate from commercerack_core::config so a shop without Stripe keys still boots.

use figment::Figment;
use figment::providers::{Env, Serialized};
use serde::{Deserialize, Serialize};

#[derive(Clone, Default, Deserialize, Serialize)]
pub struct Config {
    /// `sk_test_…` / `rk_test_…`. 🚩 never commit; inject via env / secret store.
    pub stripe_secret_key: String,
    /// `pk_test_…`, exposed to the browser by `GET …/payments/config`.
    pub stripe_publishable_key: String,
    /// `whsec_…` from the dashboard webhook endpoint or `stripe listen`.
    pub stripe_webhook_secret: String,
    /// Override API base, e.g. a wiremock server in tests.
    pub stripe_api_base: Option<String>,
    /// `manual` = authorize now, capture later; anything else = automatic capture.
    pub payments_capture: Option<String>,
}

/// 🚩 manual Debug: `{:?}` of Config (or anything embedding it, e.g. jobs::Sweeps) must never print secrets.
impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("stripe_secret_key", &"<redacted>")
            .field("stripe_publishable_key", &self.stripe_publishable_key)
            .field("stripe_webhook_secret", &"<redacted>")
            .field("stripe_api_base", &self.stripe_api_base)
            .field("payments_capture", &self.payments_capture)
            .finish()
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

#[cfg(test)]
mod tests {
    use super::Config;

    #[test]
    fn only_manual_means_manual_capture() {
        let with = |v: Option<&str>| Config {
            payments_capture: v.map(str::to_owned),
            ..Config::default()
        };
        assert!(with(Some("manual")).manual_capture());
        for v in [None, Some("automatic"), Some("Manual"), Some("")] {
            assert!(!with(v).manual_capture(), "{v:?}");
        }
    }

    #[test]
    #[allow(clippy::result_large_err)] // figment::Jail closures return figment::Error
    fn from_env_reads_only_the_stripe_keys() {
        figment::Jail::expect_with(|jail| {
            jail.set_env("STRIPE_SECRET_KEY", "sk_test_env");
            jail.set_env("PAYMENTS_CAPTURE", "manual");
            jail.set_env("CRK_STRIPE_PUBLISHABLE_KEY", "ignored: prefixed");
            let c = Config::from_env().expect("config");
            assert_eq!(c.stripe_secret_key, "sk_test_env");
            assert!(c.manual_capture());
            assert_eq!(c.stripe_publishable_key, "");
            Ok(())
        });
    }

    #[test]
    fn debug_redacts_secrets() {
        let c = super::Config {
            stripe_secret_key: "sk_test_SECRET".into(),
            stripe_webhook_secret: "whsec_SECRET".into(),
            stripe_publishable_key: "pk_test_ok".into(),
            ..Default::default()
        };
        let d = format!("{c:?}");
        assert!(!d.contains("SECRET"), "{d}");
        assert!(d.contains("pk_test_ok"));
    }
}
