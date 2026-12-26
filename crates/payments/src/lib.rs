//! commercerack-payments: Stripe PaymentIntents and PayPal orders, each optional. Card, Apple Pay and Google Pay all come from
//! `automatic_payment_methods` + Stripe's Payment / Express Checkout Element in the storefront.
//! PayPal's own buttons (JS SDK) use `paypal_http`. Webhooks feed `commercerack_order::record_payment` (order `financial_status`).
//!
//! Mounting (commercerack-api):
//! ```ignore
//! let payments = PaymentsState::new(pool.clone(), commercerack_payments::Config::from_env()?)?;
//! router.nest("/storefront/api/v1/payments", storefront_routes(payments.clone()))  // OpenApiRouter<S>
//!       .merge(webhook_routes(payments))                                          // /webhooks/{stripe,paypal}
//! ```

pub mod amount;
pub mod config;
pub mod desk;
pub mod http;
pub mod ledger;
pub mod paypal;
mod paypal_http;
pub mod status;
pub mod sweep;

use commercerack_core::Error;
pub use config::Config;
pub use http::{PaymentsApi, PaymentsState, storefront_routes, webhook_routes};
use secrecy::ExposeSecret;

/// Longest wait for one HTTP request to a payment provider.
pub(crate) const HTTP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

/// Build a Stripe client honouring `STRIPE_API_BASE` (wiremock in tests); `None` without a secret key.
///
/// # Errors
/// Invalid client configuration.
pub fn stripe_client(cfg: &Config) -> Result<Option<stripe::Client>, Error> {
    if !cfg.stripe_enabled() {
        return Ok(None);
    }
    // the library waits forever by default, and one call that hangs would stop the payments sweep
    let mut b =
        stripe::ClientBuilder::new(cfg.stripe_secret_key.expose_secret()).timeout(HTTP_TIMEOUT);
    if let Some(url) = &cfg.stripe_api_base {
        b = b.url(url.clone());
    }
    b.build()
        .map(Some)
        .map_err(|e| Error::Internal(format!("stripe client: {e}")))
}

/// Build a PayPal client honouring `PAYPAL_API_BASE`; `None` without credentials.
///
/// # Errors
/// Invalid client configuration.
pub fn paypal_client(cfg: &Config) -> Result<Option<paypal::Client>, Error> {
    cfg.paypal_enabled()
        .then(|| paypal::Client::new(cfg))
        .transpose()
}
