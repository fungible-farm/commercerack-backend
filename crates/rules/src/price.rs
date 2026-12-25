//! Bulk price changes, in minor units.

use serde::{Deserialize, Serialize};

/// Largest price the rules produce (minor units); keeps sums far from overflow.
pub const MAX_MINOR: i64 = 1_000_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PriceChange {
    /// Hundredths of a percent: `-1500` = 15 % off. Rounded to the nearest minor unit, halves up.
    Percent { basis_points: i64 },
    /// Add (or, negative, take off) a fixed amount.
    Amount { minor: i64 },
    /// The same new price for everything.
    Set { minor: i64 },
}

/// The price after `change`.
///
/// # Errors
/// The result would be negative or beyond [`MAX_MINOR`].
pub fn change(price_minor: i64, change: PriceChange) -> Result<i64, String> {
    let p = i128::from(price_minor);
    let new = match change {
        PriceChange::Percent { basis_points } => {
            (p * (10_000 + i128::from(basis_points)) + 5_000).div_euclid(10_000)
        }
        PriceChange::Amount { minor } => p + i128::from(minor),
        PriceChange::Set { minor } => i128::from(minor),
    };
    if new < 0 {
        return Err("the price would be below zero".into());
    }
    i64::try_from(new)
        .ok()
        .filter(|n| *n <= MAX_MINOR)
        .ok_or_else(|| "the price would be too large".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use PriceChange::{Amount, Percent, Set};

    #[test]
    fn changes() {
        for (price, c, want) in [
            (2500, Percent { basis_points: 1000 }, Some(2750)),
            (
                2500,
                Percent {
                    basis_points: -1500,
                },
                Some(2125),
            ),
            (999, Percent { basis_points: 1000 }, Some(1099)), // 1098.9
            (5, Percent { basis_points: 1000 }, Some(6)),      // 5.5 → up
            (4, Percent { basis_points: 1000 }, Some(4)),      // 4.4
            (
                2500,
                Percent {
                    basis_points: -10_000,
                },
                Some(0),
            ),
            (
                2500,
                Percent {
                    basis_points: -10_100,
                },
                None,
            ),
            (0, Percent { basis_points: 5000 }, Some(0)),
            (2500, Amount { minor: -500 }, Some(2000)),
            (2500, Amount { minor: -2500 }, Some(0)),
            (2500, Amount { minor: -2501 }, None),
            (2500, Set { minor: 1999 }, Some(1999)),
            (2500, Set { minor: -1 }, None),
            (0, Set { minor: MAX_MINOR }, Some(MAX_MINOR)),
            (1, Amount { minor: MAX_MINOR }, None),
            (
                i64::MAX,
                Percent {
                    basis_points: i64::MAX,
                },
                None,
            ),
        ] {
            assert_eq!(change(price, c).ok(), want, "{price} {c:?}");
        }
    }
}
