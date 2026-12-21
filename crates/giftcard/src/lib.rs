//! commercerack-giftcard: gift cards as a checkout tender.
//!
//! Codes are generated server-side (16 chars from a 30-symbol alphabet ≈ 78 bits), shown once at
//! issue, stored as sha256 of the normalized code. Balance changes are ledger rows
//! (`gift_card_transactions`) written in the same tx as the cached `balance_minor` (CHECK ≥ 0).
//! At checkout `redeem` row-locks each card, so concurrent orders cannot overspend it.

pub mod repo;

use rand::Rng;
use sha2::{Digest, Sha256};

/// Code symbols: no 0/O or 1/I/L lookalikes.
const SAFE: &[u8] = b"ABCDEFGHJKMNPQRSTVWXYZ23456789";

/// New random code, `XXXX-XXXX-XXXX-XXXX`.
#[must_use]
pub fn generate_code() -> String {
    let mut rng = rand::rng();
    let raw: Vec<u8> = (0..16)
        .map(|_| SAFE[rng.random_range(0..SAFE.len())])
        .collect();
    raw.chunks(4)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect::<Vec<_>>()
        .join("-")
}

/// Upper-case, spaces and dashes removed: what shoppers type in any format maps to one hash.
#[must_use]
pub fn normalize(code: &str) -> String {
    code.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

#[must_use]
pub fn hash(code: &str) -> Vec<u8> {
    Sha256::digest(normalize(code).as_bytes()).to_vec()
}

/// Last four characters of the normalized code (for receipts / admin lists).
#[must_use]
pub fn last4(code: &str) -> String {
    let n = normalize(code);
    let skip = n.chars().count().saturating_sub(4);
    n.chars().skip(skip).collect()
}

/// Apply cards in order until `due` is covered: each takes `min(balance, remaining)`.
/// Result has one entry per balance; `Σ ≤ due`, each `≤` its balance, all ≥ 0.
#[must_use]
pub fn allocate(due: i64, balances: &[i64]) -> Vec<i64> {
    let mut left = due.max(0);
    balances
        .iter()
        .map(|b| {
            let take = (*b).max(0).min(left);
            left -= take;
            take
        })
        .collect()
}
