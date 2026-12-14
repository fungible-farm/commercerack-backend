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
}

/// Why a code does not apply (shown to the shopper).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum Ineligible {
    Inactive,
    NotStarted,
    Expired,
    BelowMinimum { min_subtotal_minor: i64 },
    UsageLimitReached,
    AlreadyUsed,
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
            Ineligible::AlreadyUsed => f.write_str("discount code already used by this customer"),
        }
    }
}

/// Discount in minor units for `subtotal_minor` at `now`: `0 ≤ amount ≤ subtotal`.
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

/// Normalized code for lookup/display: trimmed, upper-case.
#[must_use]
pub fn normalize(code: &str) -> String {
    code.trim().to_ascii_uppercase()
}
