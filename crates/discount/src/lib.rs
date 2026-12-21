//! commercerack-discount: discount codes.
//!
//! Pricing order (cart + checkout): **discount → shipping → tax**. The discount reduces the
//! merchandise subtotal; shipping is quoted and tax computed on the discounted subtotal.
//! `amount` is pure; usage limits are enforced atomically at checkout by `repo::redeem`.

pub mod repo;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// `value` in basis points (1..=10000; 1500 = 15%), rounded down to the minor unit.
    Percentage,
    /// `value` in minor units of the shop currency, capped at the subtotal.
    Fixed,
}

impl Kind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Percentage => "percentage",
            Kind::Fixed => "fixed",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Kind> {
        match s {
            "percentage" => Some(Kind::Percentage),
            "fixed" => Some(Kind::Fixed),
            _ => None,
        }
    }
}

/// The eligibility-relevant part of a discount code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub kind: Kind,
    pub value: i64,
    pub min_subtotal_minor: i64,
    pub usage_limit: Option<i32>,
    pub usage_count: i32,
    pub starts_at: Option<DateTime<Utc>>,
    pub ends_at: Option<DateTime<Utc>>,
    pub active: bool,
    /// Code is limited to some products: `amount` gets their lines' subtotal (`eligible_subtotal`).
    pub product_scoped: bool,
}

/// Why a code does not apply (shown to the shopper).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum Ineligible {
    Inactive,
    NotStarted,
    Expired,
    BelowMinimum {
        min_subtotal_minor: i64,
    },
    UsageLimitReached,
    /// Product-scoped code, but no line of those products in the cart.
    NoEligibleItems,
    AlreadyUsed,
    /// Once-per-address code already redeemed for this shipping address.
    AddressAlreadyUsed,
}

impl std::fmt::Display for Ineligible {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Ineligible::Inactive => f.write_str("discount code is not active"),
            Ineligible::NotStarted => f.write_str("discount code is not active yet"),
            Ineligible::Expired => f.write_str("discount code has expired"),
            Ineligible::BelowMinimum { min_subtotal_minor } => {
                write!(
                    f,
                    "subtotal must be at least {min_subtotal_minor} (minor units)"
                )
            }
            Ineligible::UsageLimitReached => f.write_str("discount code usage limit reached"),
            Ineligible::NoEligibleItems => {
                f.write_str("discount code applies to no item in the cart")
            }
            Ineligible::AlreadyUsed => f.write_str("discount code already used by this customer"),
            Ineligible::AddressAlreadyUsed => {
                f.write_str("discount code already used for this shipping address")
            }
        }
    }
}

/// Merchandise a code applies to: every line when `product_ids` is empty, else only the lines
/// (`(product_id, line_total_minor)`) of those products. Saturating; e.g. toy 4900 + tee 2500 scoped
/// to the toy → 4900.
#[must_use]
pub fn eligible_subtotal(product_ids: &[uuid::Uuid], lines: &[(uuid::Uuid, i64)]) -> i64 {
    lines
        .iter()
        .filter(|(p, _)| product_ids.is_empty() || product_ids.contains(p))
        .fold(0i64, |acc, (_, t)| acc.saturating_add(*t))
}

/// Discount in minor units for `subtotal_minor` (the eligible subtotal for a product-scoped code)
/// at `now`: `0 ≤ amount ≤ subtotal`.
pub fn amount(r: &Rule, subtotal_minor: i64, now: DateTime<Utc>) -> Result<i64, Ineligible> {
    if !r.active {
        return Err(Ineligible::Inactive);
    }
    if r.starts_at.is_some_and(|s| now < s) {
        return Err(Ineligible::NotStarted);
    }
    if r.ends_at.is_some_and(|e| now >= e) {
        return Err(Ineligible::Expired);
    }
    if r.usage_limit.is_some_and(|l| r.usage_count >= l) {
        return Err(Ineligible::UsageLimitReached);
    }
    if r.product_scoped && subtotal_minor <= 0 {
        return Err(Ineligible::NoEligibleItems);
    }
    if subtotal_minor < r.min_subtotal_minor {
        return Err(Ineligible::BelowMinimum {
            min_subtotal_minor: r.min_subtotal_minor,
        });
    }
    let sub = subtotal_minor.max(0);
    let raw = match r.kind {
        Kind::Percentage => {
            let bps = i128::from(r.value.clamp(0, 10_000));
            i64::try_from(i128::from(sub) * bps / 10_000).unwrap_or(sub)
        }
        Kind::Fixed => r.value.max(0),
    };
    Ok(raw.min(sub))
}

/// Once-per-customer key: one inbox = one key. Lowercased, `+tag` stripped, provider rules
/// (Gmail/Googlemail dots) via `structured-email-address`; googlemail.com → gmail.com.
/// Unparseable input → trimmed + lowercased (never empty for non-empty input).
/// e.g. `R.E.X+a@Gmail.com` → `rex@gmail.com`.
#[must_use]
pub fn email_key(email: &str) -> String {
    use std::sync::LazyLock;
    use structured_email_address::{Config, EmailAddress};
    static CFG: LazyLock<Config> = LazyLock::new(|| {
        Config::builder()
            .strip_subaddress()
            .provider_aware()
            .lowercase_all()
            .build()
    });
    let t = email.trim();
    match EmailAddress::parse_with(t, &CFG) {
        Ok(e) => {
            let c = e.canonical();
            match c.strip_suffix("@googlemail.com") {
                Some(local) => format!("{local}@gmail.com"),
                None => c,
            }
        }
        Err(_) => t.to_lowercase(),
    }
}

/// Once-per-address key: `COUNTRY|POSTCODE|line1`, ASCII-alphanumeric, street suffixes abbreviated
/// (USPS style), names / line2 / city ignored, so one building is one key.
/// e.g. `{line1: "1, BARK st.", postal_code: "78701", country: "us"}` → `US|78701|1barkst`.
#[must_use]
pub fn address_key(a: &commercerack_core::Address) -> String {
    const SUFFIX: &[(&str, &str)] = &[
        ("street", "st"),
        ("avenue", "ave"),
        ("road", "rd"),
        ("drive", "dr"),
        ("lane", "ln"),
        ("boulevard", "blvd"),
        ("court", "ct"),
        ("place", "pl"),
        ("terrace", "ter"),
        ("highway", "hwy"),
        ("parkway", "pkwy"),
        ("circle", "cir"),
        ("square", "sq"),
        ("north", "n"),
        ("south", "s"),
        ("east", "e"),
        ("west", "w"),
    ];
    let alnum = |s: &str| -> String { s.chars().filter(char::is_ascii_alphanumeric).collect() };
    let line1: String = a
        .line1
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| {
            let w = w.to_ascii_lowercase();
            SUFFIX
                .iter()
                .find(|(long, _)| *long == w)
                .map_or(w, |(_, short)| (*short).to_owned())
        })
        .collect();
    format!(
        "{}|{}|{line1}",
        alnum(&a.country).to_ascii_uppercase(),
        alnum(&a.postal_code).to_ascii_uppercase()
    )
}

/// Normalized code for lookup/display: trimmed, upper-case.
#[must_use]
pub fn normalize(code: &str) -> String {
    code.trim().to_ascii_uppercase()
}
