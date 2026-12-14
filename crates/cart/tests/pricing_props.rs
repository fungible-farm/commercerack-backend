//! Property tests for cart pricing: subtotal = Σ unit × qty, total = subtotal + shipping + tax.

use commercerack_cart::{CartLine, subtotal, totals};
use commercerack_core::{Currency, Money};
use proptest::prelude::*;
use uuid::Uuid;

fn line(unit: i64, qty: i32) -> CartLine {
    let unit_price = Money::new(unit, Currency::USD);
    CartLine {
        variant_id: Uuid::nil(),
        product_id: Uuid::nil(),
        product_title: "p".into(),
        product_handle: "p".into(),
        variant_title: "Default".into(),
        sku: None,
        quantity: qty,
        unit_price,
        line_total: unit_price.checked_mul(i64::from(qty)).expect("line"),
        available: None,
    }
}

fn usd(a: i64) -> Money {
    Money::new(a, Currency::USD)
}

proptest! {
    #[test]
    fn subtotal_is_sum_of_unit_times_qty(ls in prop::collection::vec((0i64..10_000_000, 1i32..=1000), 0..20)) {
        let lines: Vec<_> = ls.iter().map(|&(u, q)| line(u, q)).collect();
        let want: i64 = ls.iter().map(|&(u, q)| u * i64::from(q)).sum();
        prop_assert_eq!(subtotal(Currency::USD, &lines).expect("subtotal"), usd(want));
        // order-independent
        let mut rev = lines.clone();
        rev.reverse();
        prop_assert_eq!(subtotal(Currency::USD, &rev).expect("subtotal"), usd(want));
    }

    #[test]
    fn subtotal_overflow_is_error(n in 2usize..5) {
        let lines: Vec<_> = (0..n).map(|_| line(i64::MAX / 2 + 1, 1)).collect();
        prop_assert!(subtotal(Currency::USD, &lines).is_err());
    }

    #[test]
    fn total_adds_parts_and_discount_is_zero(s in 0i64..1_000_000_000, sh in 0i64..1_000_000, t in 0i64..1_000_000) {
        let x = totals(usd(s), usd(sh), usd(t)).expect("totals");
        prop_assert_eq!(x.total, usd(s + sh + t));
        prop_assert_eq!(x.discount, usd(0));
        prop_assert!(x.total.amount_minor >= x.subtotal.amount_minor);
        prop_assert_eq!((x.subtotal, x.shipping, x.tax), (usd(s), usd(sh), usd(t)));
    }

    #[test]
    fn totals_reject_mixed_currency(s in 0i64..1000, sh in 0i64..1000) {
        prop_assert!(totals(usd(s), Money::new(sh, Currency::EUR), usd(0)).is_err());
        prop_assert!(totals(usd(s), usd(sh), Money::new(1, Currency::EUR)).is_err());
    }
}
