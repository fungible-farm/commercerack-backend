//! Order money (ISO 4217 minor units, `commercerack_core::Money`) ↔ Stripe API `amount`.
//!
//! 🤓 Stripe's `amount` unit is NOT always the ISO minor unit (<https://docs.stripe.com/currencies>):
//! - ISK, UGX: ISO exponent 0, but Stripe keeps them two-decimal for backward compatibility with the
//!   decimals always `00` (5 ISK → `500`). Sending ISO units charges 1/100 of the price.
//! - BHD, JOD, KWD, OMR, TND: three-decimal in both ISO and Stripe, but Stripe only charges whole
//!   tens of the minor unit (last digit `0`). async-stripe-types has no enum variant for them, so they
//!   travel as `Currency::Unknown("kwd")`, which serializes to the bare code.
//!
//! Every other currency: Stripe unit == ISO minor unit (USD 1999 → 19.99, JPY 500 → 500).

use std::str::FromStr;

use commercerack_core::Error;
use stripe_types::Currency;

/// ISO zero-decimal currencies that Stripe takes as two-decimal (`×100`).
const ISO0_STRIPE2: [&str; 2] = ["ISK", "UGX"];
/// Three-decimal currencies Stripe supports; amounts must be multiples of 10.
const THREE_DECIMAL: [&str; 5] = ["BHD", "JOD", "KWD", "OMR", "TND"];

fn scale(code: &str) -> i64 {
    if ISO0_STRIPE2.iter().any(|c| c.eq_ignore_ascii_case(code)) {
        100
    } else {
        1
    }
}

fn three_decimal(code: &str) -> bool {
    THREE_DECIMAL.iter().any(|c| c.eq_ignore_ascii_case(code))
}

/// Order minor units → Stripe `amount`. `to_stripe("ISK", 5)` → `Ok(500)`; `to_stripe("KWD", 5125)` → `Err`.
///
/// # Errors
/// `Invalid` when Stripe cannot charge the exact amount (3-decimal not a multiple of 10) or on overflow.
/// Never rounds: charging a different amount than the order total is worse than refusing.
pub fn to_stripe(code: &str, minor: i64) -> Result<i64, Error> {
    if three_decimal(code) && minor % 10 != 0 {
        return Err(Error::invalid(format!(
            "{} {minor}: Stripe charges three-decimal currencies in steps of 10 minor units; price the order in multiples of 0.010",
            code.to_ascii_uppercase()
        )));
    }
    minor
        .checked_mul(scale(code))
        .ok_or_else(|| Error::invalid("amount out of range"))
}

/// Stripe `amount` (webhooks: received, capturable, refunded, disputed) → order minor units.
/// `from_stripe("isk", 500)` → `5`. Stripe never reports fractional ISK/UGX, so the division is exact.
#[must_use]
pub fn from_stripe(code: &str, amount: i64) -> i64 {
    amount / scale(code)
}

/// Stripe currency for an ISO code. Known enum variants, plus the three-decimal currencies the SDK
/// lacks (`Unknown`, sent verbatim). Anything else is refused before calling Stripe.
///
/// # Errors
/// `Invalid` when Stripe does not support the currency.
pub fn stripe_currency(code: &str) -> Result<Currency, Error> {
    let lower = code.to_ascii_lowercase();
    let Ok(c) = Currency::from_str(&lower);
    match c {
        Currency::Unknown(_) if !three_decimal(code) => Err(Error::invalid(format!(
            "currency {} not supported by Stripe",
            code.to_ascii_uppercase()
        ))),
        c => Ok(c),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_decimal_and_zero_decimal_pass_through() {
        assert_eq!(to_stripe("USD", 1999).ok(), Some(1999));
        assert_eq!(to_stripe("JPY", 500).ok(), Some(500));
        assert_eq!(from_stripe("usd", 1999), 1999);
        assert_eq!(from_stripe("jpy", 500), 500);
    }

    #[test]
    fn isk_and_ugx_are_scaled_by_100() {
        assert_eq!(to_stripe("ISK", 5).ok(), Some(500));
        assert_eq!(to_stripe("UGX", 12_000).ok(), Some(1_200_000));
        assert_eq!(to_stripe("isk", 5).ok(), Some(500), "case-insensitive");
        assert_eq!(from_stripe("isk", 500), 5);
        assert_eq!(from_stripe("UGX", 1_200_000), 12_000);
    }

    #[test]
    fn three_decimal_needs_last_digit_zero() {
        assert_eq!(to_stripe("KWD", 5120).ok(), Some(5120));
        assert_eq!(to_stripe("BHD", 10).ok(), Some(10));
        for c in THREE_DECIMAL {
            assert!(to_stripe(c, 5125).is_err(), "{c}");
        }
        assert_eq!(from_stripe("kwd", 5120), 5120);
        assert!(
            to_stripe("USD", 5125).is_ok(),
            "only 3-decimal currencies are stepped"
        );
    }

    #[test]
    fn overflow_is_an_error() {
        assert!(to_stripe("ISK", i64::MAX).is_err());
        assert_eq!(to_stripe("USD", i64::MAX).ok(), Some(i64::MAX));
    }

    #[test]
    fn currency_lookup() {
        assert_eq!(stripe_currency("USD").ok(), Some(Currency::USD));
        assert_eq!(stripe_currency("ISK").ok(), Some(Currency::ISK));
        for c in THREE_DECIMAL {
            let got = stripe_currency(c).expect(c);
            assert_eq!(got.to_string(), c.to_ascii_lowercase(), "sent verbatim");
        }
        assert!(stripe_currency("XXZ").is_err());
    }
}
