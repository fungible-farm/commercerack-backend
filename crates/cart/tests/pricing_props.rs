//! Property tests for cart pricing: subtotal = Σ unit × qty, total = (subtotal − discount) + shipping + tax,
//! due = total − gift cards.

use commercerack_cart::{CartLine, discounted, subtotal, totals};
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
    fn total_adds_parts(s in 0i64..1_000_000_000, d in 0i64..1_000_000_000, sh in 0i64..1_000_000, t in 0i64..1_000_000, g in 0i64..2_000_000_000) {
        let d = d.min(s);
        let x = totals(usd(s), usd(d), usd(sh), usd(t), usd(0)).expect("totals");
        prop_assert_eq!(x.total, usd(s - d + sh + t));
        prop_assert_eq!(x.due, x.total);
        prop_assert_eq!((x.subtotal, x.discount, x.shipping, x.tax, x.gift_cards), (usd(s), usd(d), usd(sh), usd(t), usd(0)));
        prop_assert_eq!(discounted(usd(s), usd(d)).expect("base"), usd(s - d));
        let g = g.min(x.total.amount_minor);
        let y = totals(usd(s), usd(d), usd(sh), usd(t), usd(g)).expect("with cards");
        prop_assert_eq!(y.total, x.total, "gift cards are tender, not a discount");
        prop_assert_eq!(y.due, usd(x.total.amount_minor - g));
        prop_assert!(y.due.amount_minor >= 0);
    }

    #[test]
    fn out_of_range_discount_or_tender_rejected(s in 0i64..1_000_000, over in 1i64..1_000_000, sh in 0i64..1000) {
        prop_assert!(totals(usd(s), usd(s + over), usd(sh), usd(0), usd(0)).is_err(), "discount > subtotal");
        prop_assert!(totals(usd(s), usd(-over), usd(sh), usd(0), usd(0)).is_err(), "negative discount");
        prop_assert!(discounted(usd(s), usd(s + over)).is_err());
        prop_assert!(totals(usd(s), usd(0), usd(sh), usd(0), usd(s + sh + over)).is_err(), "tender > total");
        prop_assert!(totals(usd(s), usd(0), usd(sh), usd(0), usd(-over)).is_err(), "negative tender");
        prop_assert!(totals(usd(s), usd(s), usd(sh), usd(0), usd(s.min(0) + sh)).is_ok(), "boundaries inclusive");
    }

    #[test]
    fn totals_reject_mixed_currency(s in 0i64..1000, sh in 0i64..1000) {
        let eur = |a| Money::new(a, Currency::EUR);
        prop_assert!(totals(usd(s), usd(0), eur(sh), usd(0), usd(0)).is_err());
        prop_assert!(totals(usd(s), usd(0), usd(sh), eur(1), usd(0)).is_err());
        prop_assert!(totals(usd(s), eur(0), usd(sh), usd(0), usd(0)).is_err());
        prop_assert!(totals(usd(s), usd(0), usd(sh), usd(0), eur(0)).is_err());
        prop_assert!(discounted(usd(s), eur(0)).is_err());
    }
}
