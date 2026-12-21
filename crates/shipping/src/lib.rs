//! commercerack-shipping: zones (countries, optional provinces) + rates, and the pure `quote` function.
//!
//! Rules (legacy ZSHIP ideas, not a port):
//! - A zone matches when the destination country is in `countries` and either `provinces` is empty
//!   or contains the destination province. Province-specific zones win: if any matches, country-wide
//!   zones are ignored (e.g. "Hawaii + Alaska" overrides "US").
//! - `flat` rates always apply. `weight` (grams) and `price` (subtotal, minor units) rates apply when
//!   `min_value <= x < max_value` (min inclusive, max exclusive, `max_value = null` → unbounded).
//! - `free_over_minor`: subtotal ≥ threshold → the rate is quoted at 0.
//! - Quotes are sorted by price, then name.

pub mod repo;

use commercerack_core::{Money, normalize_region};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RateKind {
    /// Always applies; bounds ignored.
    Flat,
    /// Bounds are cart weight in grams.
    Weight,
    /// Bounds are cart subtotal in minor units.
    Price,
}

impl RateKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Flat => "flat",
            Self::Weight => "weight",
            Self::Price => "price",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "flat" => Some(Self::Flat),
            "weight" => Some(Self::Weight),
            "price" => Some(Self::Price),
            _ => None,
        }
    }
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

fn zone_matches(z: &Zone, country: &str, province: &str, with_provinces: bool) -> bool {
    z.countries.iter().any(|c| c.eq_ignore_ascii_case(country))
        && if with_provinces {
            !z.provinces.is_empty()
                && !province.is_empty()
                && z.provinces.iter().any(|p| normalize_region(p) == province)
        } else {
            z.provinces.is_empty()
        }
}

fn rate_applies(r: &Rate, s: &CartSummary) -> bool {
    let x = match r.kind {
        RateKind::Flat => return true,
        RateKind::Weight => s.weight_g,
        RateKind::Price => s.subtotal.amount_minor,
    };
    x >= r.min_value && r.max_value.is_none_or(|m| x < m)
}

/// Rates available for `s`, cheapest first. No matching zone → empty.
#[must_use]
pub fn quote(s: &CartSummary, zones: &[Zone], rates: &[Rate]) -> Vec<RateQuote> {
    let country = s.country.trim();
    let province = normalize_region(&s.province);
    let pick = |with_provinces| -> Vec<Uuid> {
        zones
            .iter()
            .filter(|z| zone_matches(z, country, &province, with_provinces))
            .map(|z| z.id)
            .collect()
    };
    let mut ids = pick(true);
    if ids.is_empty() {
        ids = pick(false);
    }
    let currency = s.subtotal.currency;
    let mut out: Vec<RateQuote> = rates
        .iter()
        .filter(|r| ids.contains(&r.zone_id) && rate_applies(r, s))
        .map(|r| {
            let free = r
                .free_over_minor
                .is_some_and(|t| s.subtotal.amount_minor >= t);
            RateQuote {
                rate_id: r.id,
                name: r.name.clone(),
                price: Money::new(if free { 0 } else { r.price_minor }, currency),
            }
        })
        .collect();
    out.sort_by(|a, b| (a.price.amount_minor, &a.name).cmp(&(b.price.amount_minor, &b.name)));
    out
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
