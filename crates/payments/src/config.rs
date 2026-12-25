//! Stripe and PayPal settings, read from env by `from_env` (or built by the server).
//! 🤓 kept separate from commercerack_core::config so a shop without payment keys still boots.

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
    /// `manual` = authorize now, capture later; anything else = automatic capture. Stripe only: PayPal
    /// always captures when the buyer approves.
    pub payments_capture: Option<String>,
    /// REST app client id; public, the JS SDK runs with it.
    pub paypal_client_id: String,
    /// 🚩 never commit; inject via env / secret store.
    pub paypal_client_secret: String,
    /// Id of the app's webhook on `/webhooks/paypal`; not a secret, but deliveries verify against it.
    pub paypal_webhook_id: String,
    /// `sandbox` (default) or `live`.
    pub paypal_env: Option<String>,
    /// Override API base, e.g. a wiremock server in tests.
    pub paypal_api_base: Option<String>,
}

/// How a payment provider is set up on this server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[allow(clippy::struct_excessive_bools)] // independent facts, shown one by one
pub struct ProviderStatus {
    /// `stripe` or `paypal`.
    pub provider: String,
    /// Keys are set, so customers can pay with it.
    pub enabled: bool,
    /// Real money; otherwise test mode.
    pub live: bool,
    /// The provider's confirmations are accepted. Without them paid orders stay unpaid.
    pub webhook: bool,
    /// Staff capture the money after the order; otherwise it is taken at checkout.
    pub capture_later: bool,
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
            .field("paypal_client_id", &self.paypal_client_id)
            .field("paypal_client_secret", &"<redacted>")
            .field("paypal_webhook_id", &self.paypal_webhook_id)
            .field("paypal_env", &self.paypal_env)
            .field("paypal_api_base", &self.paypal_api_base)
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
                "paypal_client_id",
                "paypal_client_secret",
                "paypal_webhook_id",
                "paypal_env",
                "paypal_api_base",
            ]))
            .extract()
            .map_err(Box::new)
    }

    #[must_use]
    pub fn stripe_enabled(&self) -> bool {
        !self.stripe_secret_key.is_empty()
    }

    #[must_use]
    pub fn paypal_enabled(&self) -> bool {
        !self.paypal_client_id.is_empty() && !self.paypal_client_secret.is_empty()
    }

    #[must_use]
    pub fn paypal_live(&self) -> bool {
        self.paypal_env.as_deref() == Some("live")
    }

    /// What is set up, without any secret.
    #[must_use]
    pub fn status(&self) -> Vec<ProviderStatus> {
        let live = |key: &str| key.starts_with("sk_live_") || key.starts_with("rk_live_");
        vec![
            ProviderStatus {
                provider: "stripe".into(),
                enabled: self.stripe_enabled(),
                live: live(&self.stripe_secret_key),
                webhook: !self.stripe_webhook_secret.is_empty(),
                capture_later: self.manual_capture(),
            },
            ProviderStatus {
                provider: "paypal".into(),
                enabled: self.paypal_enabled(),
                live: self.paypal_live(),
                webhook: !self.paypal_webhook_id.is_empty(),
                capture_later: false,
            },
        ]
    }

    /// REST base URL of the configured environment.
    #[must_use]
    pub fn paypal_base(&self) -> &str {
        match &self.paypal_api_base {
            Some(url) => url,
            None if self.paypal_live() => "https://api-m.paypal.com",
            None => "https://api-m.sandbox.paypal.com",
        }
    }

    /// Settings that would take money but lose track of it (no webhook), or are half filled in.
    ///
    /// # Errors
    /// The env var to fix.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.stripe_enabled() && self.stripe_webhook_secret.is_empty() {
            return Err("STRIPE_WEBHOOK_SECRET is required when STRIPE_SECRET_KEY is set");
        }
        if self.paypal_client_id.is_empty() != self.paypal_client_secret.is_empty() {
            return Err("PAYPAL_CLIENT_ID and PAYPAL_CLIENT_SECRET go together");
        }
        if self.paypal_enabled() && self.paypal_webhook_id.is_empty() {
            return Err("PAYPAL_WEBHOOK_ID is required when PAYPAL_CLIENT_ID is set");
        }
        if !matches!(
            self.paypal_env.as_deref(),
            None | Some("" | "sandbox" | "live")
        ) {
            return Err("PAYPAL_ENV must be sandbox or live");
        }
        Ok(())
    }

    #[must_use]
    pub fn manual_capture(&self) -> bool {
        self.payments_capture.as_deref() == Some("manual")
    }
}

#[cfg(test)]
mod tests {
    use super::Config;

    type Break = fn(&mut Config);

    #[test]
    fn status_tells_live_from_test_without_secrets() {
        let of = |f: Break| {
            let mut c = Config::default();
            f(&mut c);
            let s = c.status();
            assert_eq!([&*s[0].provider, &*s[1].provider], ["stripe", "paypal"]);
            let bits = |i: usize| [s[i].enabled, s[i].live, s[i].webhook, s[i].capture_later];
            (bits(0), bits(1))
        };
        let (off, on) = ([false; 4], [true, false, false, false]);
        assert_eq!(of(|_| ()), (off, off));
        assert_eq!(of(|c| c.stripe_secret_key = "sk_test_x".into()), (on, off));
        for f in [
            (|c| c.stripe_secret_key = "sk_live_x".into()) as Break,
            |c| c.stripe_secret_key = "rk_live_x".into(),
        ] {
            assert_eq!(of(f), ([true, true, false, false], off));
        }
        assert_eq!(
            of(|c| {
                c.stripe_webhook_secret = "whsec_x".into();
                c.payments_capture = Some("manual".into());
            }),
            ([false, false, true, true], off)
        );
        assert_eq!(
            of(|c| {
                c.paypal_client_id = "id".into();
                c.paypal_client_secret = "x".into();
            }),
            (off, on)
        );
        assert_eq!(
            of(|c| {
                c.paypal_webhook_id = "WH".into();
                c.paypal_env = Some("live".into());
            }),
            (off, [false, true, true, false])
        );
    }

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
    #[allow(clippy::result_large_err)]
    fn paypal_from_env_defaults_to_the_sandbox() {
        figment::Jail::expect_with(|jail| {
            jail.set_env("PAYPAL_CLIENT_ID", "cid");
            jail.set_env("PAYPAL_CLIENT_SECRET", "sec");
            jail.set_env("PAYPAL_WEBHOOK_ID", "WH1");
            let c = Config::from_env().expect("config");
            assert!(c.paypal_enabled() && !c.stripe_enabled() && !c.paypal_live());
            assert_eq!(c.paypal_base(), "https://api-m.sandbox.paypal.com");
            assert_eq!(c.validate(), Ok(()));
            jail.set_env("PAYPAL_ENV", "live");
            let c = Config::from_env().expect("config");
            assert!(c.paypal_live());
            assert_eq!(c.paypal_base(), "https://api-m.paypal.com");
            jail.set_env("PAYPAL_API_BASE", "http://mock");
            assert_eq!(
                Config::from_env().expect("config").paypal_base(),
                "http://mock"
            );
            Ok(())
        });
    }

    #[test]
    fn half_configured_providers_are_refused() {
        let ok = Config {
            stripe_secret_key: "sk".into(),
            stripe_webhook_secret: "wh".into(),
            paypal_client_id: "id".into(),
            paypal_client_secret: "sec".into(),
            paypal_webhook_id: "WH1".into(),
            ..Config::default()
        };
        assert_eq!(ok.validate(), Ok(()));
        assert_eq!(Config::default().validate(), Ok(()), "no payments at all");
        let broken: [(&str, Break); 5] = [
            ("STRIPE_WEBHOOK_SECRET", |c| c.stripe_webhook_secret.clear()),
            ("PAYPAL_CLIENT_SECRET", |c| c.paypal_client_secret.clear()),
            ("PAYPAL_CLIENT_ID", |c| c.paypal_client_id.clear()),
            ("PAYPAL_WEBHOOK_ID", |c| c.paypal_webhook_id.clear()),
            ("PAYPAL_ENV", |c| c.paypal_env = Some("production".into())),
        ];
        for (var, f) in broken {
            let mut c = ok.clone();
            f(&mut c);
            assert!(c.validate().is_err_and(|e| e.contains(var)), "{var}");
        }
        assert!(
            !Config {
                paypal_client_secret: String::new(),
                ..ok
            }
            .paypal_enabled()
        );
    }

    #[test]
    fn debug_redacts_secrets() {
        let c = super::Config {
            stripe_secret_key: "sk_test_SECRET".into(),
            stripe_webhook_secret: "whsec_SECRET".into(),
            stripe_publishable_key: "pk_test_ok".into(),
            paypal_client_secret: "pp_SECRET".into(),
            ..Default::default()
        };
        let d = format!("{c:?}");
        assert!(!d.contains("SECRET"), "{d}");
        assert!(d.contains("pk_test_ok"));
    }
}
