//! commercerack-shipping: zones (countries, optional provinces) + rates, and the pure `quote` function.
//!
//! The rules are in `commercerack_rules::quote`, shared with the browser.

pub mod repo;

use commercerack_core::Money;
use commercerack_rules::quote as rules;
pub use commercerack_rules::quote::RateKind;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Zone {
    pub id: Uuid,
    pub name: String,
    /// ISO 3166-1 alpha-2 codes, e.g. `["US", "CA"]`.
    pub countries: Vec<String>,
    /// Province/state codes; empty = the whole country.
    pub provinces: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Rate {
    pub id: Uuid,
    pub zone_id: Uuid,
    pub name: String,
    pub kind: RateKind,
    /// Inclusive lower bound (grams or minor units, per `kind`).
    pub min_value: i64,
    /// Exclusive upper bound; `null` = unbounded.
    pub max_value: Option<i64>,
    pub price_minor: i64,
    /// Subtotal (minor units) at or above which this rate is free.
    pub free_over_minor: Option<i64>,
}

/// What quoting needs to know about a cart.
#[derive(Debug, Clone)]
pub struct CartSummary {
    pub subtotal: Money,
    pub weight_g: i64,
    /// ISO 3166-1 alpha-2.
    pub country: String,
    /// Province/state code (`Address.region`); may be empty.
    pub province: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct RateQuote {
    pub rate_id: Uuid,
    pub name: String,
    pub price: Money,
}

/// Rates available for `s`, cheapest first. No matching zone → empty.
#[must_use]
pub fn quote(s: &CartSummary, zones: &[Zone], rates: &[Rate]) -> Vec<RateQuote> {
    let zones: Vec<rules::Zone<Uuid>> = zones
        .iter()
        .map(|z| rules::Zone {
            id: z.id,
            countries: z.countries.clone(),
            provinces: z.provinces.clone(),
        })
        .collect();
    let rates: Vec<rules::Rate<Uuid>> = rates
        .iter()
        .map(|r| rules::Rate {
            id: r.id,
            zone_id: r.zone_id,
            name: r.name.clone(),
            kind: r.kind,
            min_value: r.min_value,
            max_value: r.max_value,
            price_minor: r.price_minor,
            free_over_minor: r.free_over_minor,
        })
        .collect();
    let basket = rules::Basket {
        subtotal_minor: s.subtotal.amount_minor,
        weight_g: s.weight_g,
        country: s.country.clone(),
        province: s.province.clone(),
    };
    rules::shipping(&basket, &zones, &rates)
        .into_iter()
        .map(|q| RateQuote {
            rate_id: q.rate_id,
            name: q.name,
            price: Money::new(q.price_minor, s.subtotal.currency),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use commercerack_core::Currency;

    #[derive(Deserialize)]
    struct Case {
        name: String,
        subtotal_minor: i64,
        weight_g: i64,
        country: String,
        province: String,
        want: Vec<(String, i64)>,
    }

    #[derive(Deserialize)]
    struct Fixture {
        zones: Vec<Zone>,
        rates: Vec<Rate>,
        cases: Vec<Case>,
    }

    #[test]
    fn quote_cases_from_fixture() {
        let f: Fixture = serde_json::from_str(include_str!("../tests/fixtures/quote_cases.json"))
            .expect("fixture");
        assert!(f.cases.len() >= 8);
        for c in f.cases {
            let s = CartSummary {
                subtotal: Money::new(c.subtotal_minor, Currency::USD),
                weight_g: c.weight_g,
                country: c.country,
                province: c.province,
            };
            let got: Vec<(String, i64)> = quote(&s, &f.zones, &f.rates)
                .into_iter()
                .map(|q| (q.name, q.price.amount_minor))
                .collect();
            assert_eq!(got, c.want, "{}", c.name);
        }
    }

    #[test]
    fn kind_roundtrip() {
        for k in [RateKind::Flat, RateKind::Weight, RateKind::Price] {
            assert_eq!(RateKind::parse(k.as_str()), Some(k));
        }
        assert_eq!(RateKind::parse("zone"), None);
    }
}
