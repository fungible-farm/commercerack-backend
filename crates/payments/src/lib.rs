//! commercerack-payments: Stripe PaymentIntents. Card, Apple Pay and Google Pay all come from
//! `automatic_payment_methods` + Stripe's Payment / Express Checkout Element in the storefront.
//! Webhooks feed `commercerack_order::record_payment` (order `financial_status`).
//!
//! Mounting (commercerack-api):
//! ```ignore
//! let payments = PaymentsState::new(pool.clone(), commercerack_payments::Config::from_env()?)?;
//! router.nest("/storefront/api/v1/payments", storefront_routes(payments.clone()))  // OpenApiRouter<S>
//!       .merge(webhook_routes(payments))                                          // /webhooks/stripe
//! ```

pub mod amount;
pub mod config;
pub mod http;
pub mod ledger;
pub mod status;
pub mod sweep;

pub use config::Config;
pub use http::{PaymentsApi, PaymentsState, storefront_routes, webhook_routes};

/// Build a Stripe client honouring `STRIPE_API_BASE` (wiremock in tests).
///
/// # Errors
/// Invalid client configuration.
pub fn stripe_client(cfg: &Config) -> Result<stripe::Client, stripe::StripeError> {
    let mut b = stripe::ClientBuilder::new(cfg.stripe_secret_key.clone());
    if let Some(url) = &cfg.stripe_api_base {
        b = b.url(url.clone());
    }
    b.build()
}
