//! Property tests: integer money arithmetic is exact, checked, and currency-safe.

use commercerack_core::{Currency, Money};
use proptest::prelude::*;

fn ccy() -> impl Strategy<Value = Currency> {
    prop_oneof![
        Just(Currency::USD),
        Just(Currency::JPY),
        Just(Currency::KWD),
        Just(Currency::EUR)
    ]
}

proptest! {
    #[test]
    fn add_is_exact_or_overflow_error(a in any::<i64>(), b in any::<i64>(), c in ccy()) {
        let got = Money::new(a, c).checked_add(Money::new(b, c));
        match a.checked_add(b) {
            Some(s) => prop_assert_eq!(got.ok(), Some(Money::new(s, c))),
            None => prop_assert!(got.is_err()),
        }
    }

    #[test]
    fn add_commutes_and_zero_is_identity(a in -1_000_000_000i64..1_000_000_000, b in -1_000_000_000i64..1_000_000_000, c in ccy()) {
        let (x, y) = (Money::new(a, c), Money::new(b, c));
        prop_assert_eq!(x.checked_add(y).ok(), y.checked_add(x).ok());
        prop_assert_eq!(x.checked_add(Money::zero(c)).ok(), Some(x));
    }

    #[test]
    fn mul_is_exact_or_overflow_error(a in any::<i64>(), q in any::<i64>(), c in ccy()) {
        let got = Money::new(a, c).checked_mul(q);
        match a.checked_mul(q) {
            Some(p) => prop_assert_eq!(got.ok(), Some(Money::new(p, c))),
            None => prop_assert!(got.is_err()),
        }
    }

    #[test]
    fn mul_equals_repeated_add(a in -1_000_000i64..1_000_000, q in 0i64..50, c in ccy()) {
        let x = Money::new(a, c);
        let summed = (0..q).try_fold(Money::zero(c), |acc, _| acc.checked_add(x)).ok();
        prop_assert_eq!(x.checked_mul(q).ok(), summed);
    }

    #[test]
    fn mixed_currency_never_adds(a in any::<i64>(), b in any::<i64>()) {
        prop_assert!(Money::new(a, Currency::USD).checked_add(Money::new(b, Currency::EUR)).is_err());
    }

    #[test]
    fn serde_roundtrip(a in any::<i64>(), c in ccy()) {
        let m = Money::new(a, c);
        let back: Money = serde_json::from_value(serde_json::to_value(m).expect("ser")).expect("de");
        prop_assert_eq!(back, m);
    }
}
