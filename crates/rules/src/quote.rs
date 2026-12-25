//! What a customer pays on top of the goods: shipping rates and tax for a destination, in minor units.
//!
//! Shipping:
//! - A zone matches when the destination country is in `countries` and either `provinces` is empty or
//!   contains the destination province. Province-specific zones win: if any matches, country-wide zones
//!   are ignored (e.g. "Hawaii + Alaska" overrides "US").
//! - `flat` rates always apply. `weight` (grams) and `price` (subtotal) rates apply when
//!   `min_value <= x < max_value` (`max_value = None` → unbounded).
//! - `free_over_minor`: subtotal ≥ threshold → the rate costs 0.
//! - Cheapest first, then by name.
//!
//! Tax:
//! - A rate applies when its country matches and its province is `None` (country-wide) or matches.
//! - Applicable rates **stack** (CA GST 5 % + BC PST 7 %). Each rate's base is the subtotal, plus shipping
//!   when that rate is `shipping_taxable`. Each line is rounded on its own, half-even.

use serde::{Deserialize, Serialize};

/// `Id` is a UUID on the server and a string in the browser.
#[derive(Debug, Clone, Deserialize)]
pub struct Zone<Id> {
    pub id: Id,
    /// ISO 3166-1 alpha-2 codes.
    pub countries: Vec<String>,
    /// Province/state codes; empty = the whole country.
    pub provinces: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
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

#[derive(Debug, Clone, Deserialize)]
pub struct Rate<Id> {
    pub id: Id,
    pub zone_id: Id,
    pub name: String,
    pub kind: RateKind,
    pub min_value: i64,
    pub max_value: Option<i64>,
    pub price_minor: i64,
    pub free_over_minor: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TaxRate {
    pub country: String,
    pub province: Option<String>,
    /// Basis points: 2000 = 20 %.
    pub rate_bps: i32,
    pub name: String,
    pub shipping_taxable: bool,
}

/// The goods (after any discount) and where they go.
#[derive(Debug, Clone, Deserialize)]
pub struct Basket {
    pub subtotal_minor: i64,
    pub weight_g: i64,
    /// ISO 3166-1 alpha-2.
    pub country: String,
    /// Province/state code; may be empty.
    pub province: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Quote<Id> {
    pub rate_id: Id,
    pub name: String,
    pub price_minor: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TaxLine {
    pub name: String,
    pub rate_bps: i32,
    pub amount_minor: i64,
}

/// One way to have the basket delivered, with everything the customer would pay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Estimate<Id> {
    /// `None` when nothing ships there.
    pub shipping: Option<Quote<Id>>,
    pub taxes: Vec<TaxLine>,
    pub total_minor: i64,
}

/// Region/province codes compare trimmed + case-insensitively (`"on"` == `"ON"`).
#[must_use]
pub fn normalize_region(region: &str) -> String {
    region.trim().to_ascii_uppercase()
}

fn zone_matches<Id>(z: &Zone<Id>, country: &str, province: &str, with_provinces: bool) -> bool {
    z.countries.iter().any(|c| c.eq_ignore_ascii_case(country))
        && if with_provinces {
            !province.is_empty() && z.provinces.iter().any(|p| normalize_region(p) == province)
        } else {
            z.provinces.is_empty()
        }
}

fn rate_applies<Id>(r: &Rate<Id>, b: &Basket) -> bool {
    let x = match r.kind {
        RateKind::Flat => return true,
        RateKind::Weight => b.weight_g,
        RateKind::Price => b.subtotal_minor,
    };
    x >= r.min_value && r.max_value.is_none_or(|m| x < m)
}

/// Rates available for `b`, cheapest first. No matching zone → empty.
#[must_use]
pub fn shipping<Id: Clone + PartialEq>(
    b: &Basket,
    zones: &[Zone<Id>],
    rates: &[Rate<Id>],
) -> Vec<Quote<Id>> {
    let country = b.country.trim();
    let province = normalize_region(&b.province);
    let pick = |with_provinces| -> Vec<&Id> {
        zones
            .iter()
            .filter(|z| zone_matches(z, country, &province, with_provinces))
            .map(|z| &z.id)
            .collect()
    };
    let mut ids = pick(true);
    if ids.is_empty() {
        ids = pick(false);
    }
    let mut out: Vec<Quote<Id>> = rates
        .iter()
        .filter(|r| ids.contains(&&r.zone_id) && rate_applies(r, b))
        .map(|r| {
            let free = r.free_over_minor.is_some_and(|t| b.subtotal_minor >= t);
            Quote {
                rate_id: r.id.clone(),
                name: r.name.clone(),
                price_minor: if free { 0 } else { r.price_minor },
            }
        })
        .collect();
    out.sort_by(|x, y| (x.price_minor, &x.name).cmp(&(y.price_minor, &y.name)));
    out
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

/// Tax lines on the basket's goods (+ `shipping_minor` where taxable), country-wide rates first.
///
/// # Errors
/// Negative amounts, or a sum beyond `i64`.
pub fn tax(b: &Basket, shipping_minor: i64, rates: &[TaxRate]) -> Result<Vec<TaxLine>, String> {
    if b.subtotal_minor < 0 || shipping_minor < 0 {
        return Err("negative taxable amount".into());
    }
    let province = normalize_region(&b.province);
    let mut applicable: Vec<&TaxRate> = rates
        .iter()
        .filter(|r| {
            r.country.eq_ignore_ascii_case(b.country.trim())
                && r.province
                    .as_deref()
                    .is_none_or(|p| !province.is_empty() && normalize_region(p) == province)
        })
        .collect();
    applicable
        .sort_by(|x, y| (x.province.is_some(), &x.name).cmp(&(y.province.is_some(), &y.name)));
    applicable
        .into_iter()
        .map(|r| {
            let base = if r.shipping_taxable {
                b.subtotal_minor
                    .checked_add(shipping_minor)
                    .ok_or("tax overflow")?
            } else {
                b.subtotal_minor
            };
            Ok(TaxLine {
                name: r.name.clone(),
                rate_bps: r.rate_bps,
                amount_minor: i64::try_from(round_half_even(
                    i128::from(base) * i128::from(r.rate_bps.max(0)),
                    10_000,
                ))
                .map_err(|_| "tax overflow")?,
            })
        })
        .collect()
}

/// Every way to deliver `b` with its tax and total, as checkout would charge it. When nothing ships
/// there, one estimate without shipping.
///
/// # Errors
/// As [`tax`].
pub fn estimate<Id: Clone + PartialEq>(
    b: &Basket,
    zones: &[Zone<Id>],
    rates: &[Rate<Id>],
    taxes: &[TaxRate],
) -> Result<Vec<Estimate<Id>>, String> {
    let quotes = shipping(b, zones, rates);
    let ways: Vec<Option<Quote<Id>>> = if quotes.is_empty() {
        vec![None]
    } else {
        quotes.into_iter().map(Some).collect()
    };
    ways.into_iter()
        .map(|shipping| {
            let price = shipping.as_ref().map_or(0, |q| q.price_minor);
            let lines = tax(b, price, taxes)?;
            let total_minor = lines
                .iter()
                .map(|l| l.amount_minor)
                .chain([price])
                .try_fold(b.subtotal_minor, i64::checked_add)
                .ok_or("the total is too large")?;
            Ok(Estimate {
                shipping,
                taxes: lines,
                total_minor,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn basket(subtotal_minor: i64, country: &str) -> Basket {
        Basket {
            subtotal_minor,
            weight_g: 0,
            country: country.into(),
            province: String::new(),
        }
    }

    fn setup() -> (
        Vec<Zone<&'static str>>,
        Vec<Rate<&'static str>>,
        Vec<TaxRate>,
    ) {
        let rate = |id, price_minor, free_over_minor| Rate {
            id,
            zone_id: "au",
            name: id.into(),
            kind: RateKind::Flat,
            min_value: 0,
            max_value: None,
            price_minor,
            free_over_minor,
        };
        (
            vec![Zone {
                id: "au",
                countries: vec!["AU".into()],
                provinces: vec![],
            }],
            vec![rate("express", 2000, None), rate("post", 1000, Some(5000))],
            vec![TaxRate {
                country: "AU".into(),
                province: None,
                rate_bps: 1000,
                name: "GST".into(),
                shipping_taxable: true,
            }],
        )
    }

    #[test]
    fn estimates_add_shipping_and_tax() {
        let (z, r, t) = setup();
        let of = |subtotal| {
            estimate(&basket(subtotal, "AU"), &z, &r, &t)
                .expect("estimate")
                .into_iter()
                .map(|e| {
                    let q = e.shipping.expect("ships");
                    (
                        q.rate_id,
                        q.price_minor,
                        e.taxes[0].amount_minor,
                        e.total_minor,
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            of(4000),
            [("post", 1000, 500, 5500), ("express", 2000, 600, 6600)]
        );
        assert_eq!(
            of(5000),
            [("post", 0, 500, 5500), ("express", 2000, 700, 7700)]
        );
    }

    #[test]
    fn where_nothing_ships_the_goods_are_still_priced() {
        let (z, r, t) = setup();
        assert_eq!(
            estimate(&basket(4000, "NZ"), &z, &r, &t),
            Ok(vec![Estimate {
                shipping: None,
                taxes: vec![],
                total_minor: 4000
            }])
        );
    }

    #[test]
    fn negative_and_huge_amounts_are_errors() {
        let (z, r, t) = setup();
        assert!(estimate(&basket(-1, "AU"), &z, &r, &t).is_err());
        assert!(estimate(&basket(i64::MAX, "AU"), &z, &r, &t).is_err());
        assert!(tax(&basket(0, "AU"), 0, &t).is_ok());
        assert!(tax(&basket(0, "AU"), -1, &t).is_err());
    }
}
