//! Money = i64 minor units + ISO 4217 currency. Never f64.
//! 🤓 minor-unit exponent comes from iso_currency (JPY=0, USD=2, KWD=3); never assume ×100.

use serde::{Deserialize, Serialize};

pub use iso_currency::Currency;

use crate::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct Money {
    /// Amount in minor units, e.g. 1999 = $19.99 USD.
    pub amount_minor: i64,
    /// ISO 4217 alpha code, e.g. "USD".
    #[schema(value_type = String, example = "USD")]
    pub currency: Currency,
}

impl Money {
    #[must_use]
    pub fn new(amount_minor: i64, currency: Currency) -> Self {
        Self {
            amount_minor,
            currency,
        }
    }

    #[must_use]
    pub fn zero(currency: Currency) -> Self {
        Self::new(0, currency)
    }

    /// Checked add; currencies must match.
    pub fn checked_add(self, o: Money) -> Result<Money, Error> {
        self.same(o)?;
        self.amount_minor
            .checked_add(o.amount_minor)
            .map(|a| Money::new(a, self.currency))
            .ok_or_else(|| Error::invalid("money overflow"))
    }

    /// Checked multiply by a quantity.
    pub fn checked_mul(self, qty: i64) -> Result<Money, Error> {
        self.amount_minor
            .checked_mul(qty)
            .map(|a| Money::new(a, self.currency))
            .ok_or_else(|| Error::invalid("money overflow"))
    }

    fn same(self, o: Money) -> Result<(), Error> {
        if self.currency == o.currency {
            Ok(())
        } else {
            Err(Error::invalid("currency mismatch"))
        }
    }

    /// Minor-unit exponent (USD → 2, JPY → 0).
    #[must_use]
    pub fn exponent(self) -> u16 {
        self.currency.exponent().unwrap_or(0)
    }
}

/// Parse an uppercase ISO code as stored in `char(3)` columns. `parse_currency("USD")` → `Ok(Currency::USD)`.
pub fn parse_currency(code: &str) -> Result<Currency, Error> {
    Currency::from_code(code.trim())
        .ok_or_else(|| Error::invalid(format!("unknown currency {code}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_mul_and_mismatch() {
        let a = Money::new(1999, Currency::USD);
        assert_eq!(a.checked_mul(3).expect("mul").amount_minor, 5997);
        assert_eq!(a.checked_add(a).expect("add").amount_minor, 3998);
        assert!(a.checked_add(Money::new(1, Currency::EUR)).is_err());
        assert!(Money::new(i64::MAX, Currency::USD).checked_mul(2).is_err());
    }

    #[test]
    fn exponent_from_iso() {
        assert_eq!(Money::zero(Currency::USD).exponent(), 2);
        assert_eq!(Money::zero(Currency::JPY).exponent(), 0);
    }

    #[test]
    fn serde_shape() {
        let j = serde_json::to_value(Money::new(500, Currency::AUD)).expect("json");
        assert_eq!(
            j,
            serde_json::json!({"amount_minor": 500, "currency": "AUD"})
        );
        assert_eq!(parse_currency("USD").expect("usd"), Currency::USD);
        assert!(parse_currency("XXZ").is_err());
    }
}
