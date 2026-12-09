//! commercerack-payments: Stripe PaymentIntents (card, Apple Pay, Google Pay via the Payment /
//! Express Checkout Element) replacing the legacy `lib/ZPAY/*.pm` gateways.
//! Order state stays in legacy ZPAY 3-digit codes so Perl and Rust can share `ORDERS`.

pub mod config;
pub mod http;
pub mod status;
pub mod store;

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
