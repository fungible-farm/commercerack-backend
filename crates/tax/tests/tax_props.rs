//! Property tests for `round_half_even` and `compute`.

use commercerack_core::{Currency, Money};
use commercerack_tax::{TaxRate, compute, round_half_even};
use proptest::prelude::*;
use uuid::Uuid;

fn rate(country: &str, province: Option<&str>, bps: i32, ship: bool, name: &str) -> TaxRate {
    TaxRate {
        id: Uuid::nil(),
        country: country.into(),
        province: province.map(Into::into),
        rate_bps: bps,
        name: name.into(),
        shipping_taxable: ship,
    }
}

fn usd(a: i64) -> Money {
    Money::new(a, Currency::USD)
}

fn rates() -> impl Strategy<Value = Vec<TaxRate>> {
    prop::collection::vec(
        (
            prop_oneof![Just("CA"), Just("US"), Just("GB")],
            prop_oneof![Just(None), Just(Some("BC")), Just(Some("ON"))],
            0i32..=10_000,
            any::<bool>(),
            "[a-z]{1,4}",
        )
            .prop_map(|(c, p, b, s, n)| rate(c, p, b, s, &n)),
        0..6,
    )
}

proptest! {
    /// |exact - rounded| <= 1/2, and exact ties go to the even neighbour.
    #[test]
    fn half_even_is_nearest(num in 0i128..1_000_000_000_000, den in 1i128..100_000) {
        let r = round_half_even(num, den);
        let diff2 = (num - r * den) * 2; // 2·(exact − r)·den
        prop_assert!(diff2.abs() <= den);
        if diff2.abs() == den {
            prop_assert_eq!(r % 2, 0, "tie must round to even");
        }
    }

    /// Rounding is monotone in the numerator.
    #[test]
    fn half_even_monotone(a in 0i128..1_000_000_000, b in 0i128..1_000_000_000, den in 1i128..100_000) {
        let (lo, hi) = (a.min(b), a.max(b));
        prop_assert!(round_half_even(lo, den) <= round_half_even(hi, den));
    }

    /// total == Σ lines; every line ≥ 0 and ≤ its base; lines ≤ base·rate rounded up.
    #[test]
    fn totals_sum_lines_never_negative(sub in 0i64..10_000_000_000, ship in 0i64..1_000_000, rs in rates(),
                                       country in prop_oneof![Just("CA"), Just("ca"), Just("US"), Just("FR")],
                                       prov in prop_oneof![Just(""), Just("bc"), Just("ON")]) {
        let t = compute(usd(sub), usd(ship), country, prov, &rs).expect("compute");
        let sum: i64 = t.lines.iter().map(|l| l.amount.amount_minor).sum();
        prop_assert_eq!(t.total.amount_minor, sum);
        prop_assert!(t.total.amount_minor >= 0);
        for l in &t.lines {
            prop_assert!(l.amount.amount_minor >= 0);
            prop_assert!(l.amount.amount_minor <= sub + ship, "{l:?}");
            prop_assert_eq!(l.amount.currency, Currency::USD);
        }
        // no destination match → no tax
        if country == "FR" {
            prop_assert!(t.lines.is_empty());
        }
    }

    /// More rate → never less tax; more subtotal → never less tax.
    #[test]
    fn monotone_in_rate_and_base(sub in 0i64..1_000_000_000, extra in 0i64..1_000_000, ship in 0i64..100_000,
                                 bps in 0i32..10_000, dbps in 0i32..1_000, taxable in any::<bool>()) {
        let at = |s: i64, b: i32| {
            compute(usd(s), usd(ship), "GB", "", &[rate("GB", None, b, taxable, "VAT")]).expect("compute").total.amount_minor
        };
        prop_assert!(at(sub, bps) <= at(sub, bps + dbps));
        prop_assert!(at(sub, bps) <= at(sub + extra, bps));
    }

    /// Shipping only affects shipping-taxable rates.
    #[test]
    fn shipping_untaxed_unless_flagged(sub in 0i64..1_000_000, ship in 0i64..1_000_000, bps in 0i32..10_000) {
        let r = [rate("GB", None, bps, false, "VAT")];
        let a = compute(usd(sub), usd(ship), "GB", "", &r).expect("c");
        let b = compute(usd(sub), usd(0), "GB", "", &r).expect("c");
        prop_assert_eq!(a.total, b.total);
    }

    /// Negative rates (bad data) never produce negative tax.
    #[test]
    fn negative_rate_is_zero(sub in 0i64..1_000_000, bps in i32::MIN..0) {
        let t = compute(usd(sub), usd(0), "GB", "", &[rate("GB", None, bps, false, "x")]).expect("c");
        prop_assert_eq!(t.total.amount_minor, 0);
    }

    /// Huge inputs error instead of wrapping.
    #[test]
    fn overflow_is_error_not_wrap(sub in (i64::MAX - 1000)..=i64::MAX, ship in 1001i64..1_000_000) {
        let r = [rate("GB", None, 2000, true, "VAT")];
        prop_assert!(compute(usd(sub), usd(ship), "GB", "", &r).is_err());
    }
}
