//! commercerack-payments: Stripe PaymentIntents. Card, Apple Pay and Google Pay all come from
//! `automatic_payment_methods` + Stripe's Payment / Express Checkout Element in the storefront.
//!
//! Mounting (commercerack-api): `storefront_routes(state)` at `/storefront/api/v1/payments`,
//! `webhook_routes(state)` at the root (serves `/webhooks/stripe`).

pub mod config;
pub mod http;
pub mod status;
pub mod store;

pub use http::{Payments, PaymentsApi, storefront_routes, webhook_routes};

/// Build a Stripe client honouring `STRIPE_API_BASE` (stripe-mock in tests).
///
/// # Errors
/// Invalid client configuration.
pub fn stripe_client(cfg: &config::Config) -> Result<stripe::Client, stripe::StripeError> {
    let mut b = stripe::ClientBuilder::new(cfg.stripe_secret_key.clone());
    if let Some(url) = &cfg.stripe_api_base {
        b = b.url(url.clone());
    }
    b.build()
}
