//! Order money (ISO 4217 minor units, `commercerack_core::Money`) ↔ Stripe API `amount`.
//!
//! 🤓 Supported: major currencies where Stripe's `amount` unit equals the ISO minor unit (USD 1999 → 19.99,
//! JPY 500 → 500). Currencies whose Stripe unit differs (ISK/UGX ×100; BHD/JOD/KWD/OMR/TND three-decimal in
//! steps of 10) are refused up front rather than mis-charged: owner decision, not needed.
//! <https://docs.stripe.com/currencies>

use std::str::FromStr;

use commercerack_core::Error;
use stripe_types::Currency;

/// Stripe unit != ISO minor unit; unsupported (see module docs).
const UNSUPPORTED: [&str; 7] = ["ISK", "UGX", "BHD", "JOD", "KWD", "OMR", "TND"];

/// Stripe currency for an ISO code.
///
/// # Errors
/// `Invalid` when Stripe does not know the currency or its unit differs from the ISO minor unit.
pub fn stripe_currency(code: &str) -> Result<Currency, Error> {
    let upper = code.to_ascii_uppercase();
    let Ok(c) = Currency::from_str(&code.to_ascii_lowercase());
    if matches!(c, Currency::Unknown(_)) || UNSUPPORTED.contains(&upper.as_str()) {
        return Err(Error::invalid(format!(
            "currency {upper} not supported by Stripe checkout"
        )));
    }
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn major_currencies_pass() {
        for c in ["USD", "eur", "GBP", "AUD", "CAD", "JPY", "CHF"] {
            assert!(stripe_currency(c).is_ok(), "{c}");
        }
    }

    #[test]
    fn unit_mismatch_and_unknown_currencies_are_refused() {
        for c in UNSUPPORTED {
            assert!(stripe_currency(c).is_err(), "{c}");
        }
        assert!(stripe_currency("XXZ").is_err());
    }
}
