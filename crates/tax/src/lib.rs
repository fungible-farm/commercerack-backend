//! commercerack-tax: destination-based tax rates and the pure `compute` function.
//!
//! Rule (documented contract):
//! - A rate applies when its `country` equals the destination country and its `province` is either
//!   `null` (country-wide) or equals the destination province (case-insensitive).
//! - Applicable rates **stack** (add): country-wide + province rate, e.g. CA GST 5% + BC PST 7%.
//!   For a province that *replaces* the national rate, configure province rates only (as in the US).
//! - Each rate's base is the subtotal, plus shipping when that rate is `shipping_taxable`.
//! - Each tax line is rounded independently to minor units, half-even (banker's rounding);
//!   the total is the sum of the rounded lines.

pub mod repo;

use commercerack_core::{Error, Money, normalize_region};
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

/// `num / den` rounded half-even, for `num >= 0`, `den > 0`. `round_half_even(25, 10)` → 2.
#[must_use]
pub fn round_half_even(num: i128, den: i128) -> i128 {
    let (q, r) = (num / den, num % den);
    match (2 * r).cmp(&den) {
        std::cmp::Ordering::Less => q,
        std::cmp::Ordering::Greater => q + 1,
        std::cmp::Ordering::Equal => q + (q & 1),
    }
}

fn applies(r: &TaxRate, country: &str, province: &str) -> bool {
    r.country.eq_ignore_ascii_case(country)
        && r.province
            .as_deref()
            .is_none_or(|p| !province.is_empty() && normalize_region(p) == province)
}

/// Tax on `subtotal` (+ `shipping` where taxable) for a destination. Amounts must be ≥ 0.
pub fn compute(
    subtotal: Money,
    shipping: Money,
    country: &str,
    province: &str,
    rates: &[TaxRate],
) -> Result<Tax, Error> {
    if subtotal.amount_minor < 0 || shipping.amount_minor < 0 {
        return Err(Error::invalid("negative taxable amount"));
    }
    let currency = subtotal.currency;
    let province = normalize_region(province);
    let mut applicable: Vec<&TaxRate> = rates
        .iter()
        .filter(|r| applies(r, country.trim(), &province))
        .collect();
    applicable
        .sort_by(|a, b| (a.province.is_some(), &a.name).cmp(&(b.province.is_some(), &b.name)));
    let mut total = Money::zero(currency);
    let mut lines = Vec::with_capacity(applicable.len());
    for r in applicable {
        let base = if r.shipping_taxable {
            subtotal.checked_add(shipping)?
        } else {
            subtotal
        };
        let amount = i64::try_from(round_half_even(
            i128::from(base.amount_minor) * i128::from(r.rate_bps.max(0)),
            10_000,
        ))
        .map_err(|_| Error::invalid("tax overflow"))?;
        let amount = Money::new(amount, currency);
        total = total.checked_add(amount)?;
        lines.push(TaxLine {
            name: r.name.clone(),
            rate_bps: r.rate_bps,
            amount,
        });
    }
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
