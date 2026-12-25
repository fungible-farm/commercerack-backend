//! commercerack-tax: destination-based tax rates and the pure `compute` function.
//!
//! The rules are in `commercerack_rules::quote`, shared with the browser.

pub mod repo;

use commercerack_core::{Error, Money};
use commercerack_rules::quote as rules;
pub use commercerack_rules::quote::round_half_even;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TaxRate {
    pub id: Uuid,
    /// ISO 3166-1 alpha-2.
    pub country: String,
    /// Province/state code; `null` = whole country.
    pub province: Option<String>,
    /// Basis points: 2000 = 20%.
    pub rate_bps: i32,
    pub name: String,
    pub shipping_taxable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct TaxLine {
    pub name: String,
    pub rate_bps: i32,
    pub amount: Money,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tax {
    pub lines: Vec<TaxLine>,
    pub total: Money,
}

/// Tax on `subtotal` (+ `shipping` where taxable) for a destination. Amounts must be ≥ 0.
pub fn compute(
    subtotal: Money,
    shipping: Money,
    country: &str,
    province: &str,
    rates: &[TaxRate],
) -> Result<Tax, Error> {
    let currency = subtotal.currency;
    let rates: Vec<rules::TaxRate> = rates
        .iter()
        .map(|r| rules::TaxRate {
            country: r.country.clone(),
            province: r.province.clone(),
            rate_bps: r.rate_bps,
            name: r.name.clone(),
            shipping_taxable: r.shipping_taxable,
        })
        .collect();
    let basket = rules::Basket {
        subtotal_minor: subtotal.amount_minor,
        weight_g: 0,
        country: country.into(),
        province: province.into(),
    };
    let lines: Vec<TaxLine> = rules::tax(&basket, shipping.amount_minor, &rates)
        .map_err(Error::invalid)?
        .into_iter()
        .map(|l| TaxLine {
            name: l.name,
            rate_bps: l.rate_bps,
            amount: Money::new(l.amount_minor, currency),
        })
        .collect();
    let total = lines
        .iter()
        .try_fold(Money::zero(currency), |sum, l| sum.checked_add(l.amount))?;
    Ok(Tax { lines, total })
}

#[cfg(test)]
mod tests {
    use super::*;
    use commercerack_core::Currency;

    #[derive(Deserialize)]
    struct Case {
        name: String,
        subtotal_minor: i64,
        shipping_minor: i64,
        country: String,
        province: String,
        want: Vec<(String, i64)>,
    }

    #[derive(Deserialize)]
    struct Fixture {
        rates: Vec<TaxRate>,
        cases: Vec<Case>,
    }

    #[test]
    fn tax_cases_from_fixture() {
        let f: Fixture = serde_json::from_str(include_str!("../tests/fixtures/tax_cases.json"))
            .expect("fixture");
        assert!(f.cases.len() >= 8);
        for c in f.cases {
            let t = compute(
                Money::new(c.subtotal_minor, Currency::USD),
                Money::new(c.shipping_minor, Currency::USD),
                &c.country,
                &c.province,
                &f.rates,
            )
            .expect("compute");
            let got: Vec<(String, i64)> = t
                .lines
                .iter()
                .map(|l| (l.name.clone(), l.amount.amount_minor))
                .collect();
            assert_eq!(got, c.want, "{}", c.name);
            let sum: i64 = c.want.iter().map(|w| w.1).sum();
            assert_eq!(t.total.amount_minor, sum, "{}", c.name);
        }
    }

    #[test]
    fn half_even_and_guards() {
        assert_eq!(
            [5, 15, 25, 14, 16].map(|n| round_half_even(n, 10)),
            [0, 2, 2, 1, 2]
        );
        let usd = Money::zero(Currency::USD);
        assert!(compute(Money::new(-1, Currency::USD), usd, "GB", "", &[]).is_err());
    }
}
