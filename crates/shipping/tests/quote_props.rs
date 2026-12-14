//! Property tests for `quote`: bounds, free-over threshold, ordering, zone precedence.

use commercerack_core::{Currency, Money};
use commercerack_shipping::{CartSummary, Rate, RateKind, Zone, quote};
use proptest::prelude::*;
use uuid::Uuid;

const US: Uuid = Uuid::from_u128(1);
const HI: Uuid = Uuid::from_u128(2);

fn zones() -> Vec<Zone> {
    vec![
        Zone {
            id: US,
            name: "US".into(),
            countries: vec!["US".into()],
            provinces: vec![],
        },
        Zone {
            id: HI,
            name: "HI".into(),
            countries: vec!["US".into()],
            provinces: vec!["HI".into()],
        },
    ]
}

/// Valid rates as the admin API admits them (min ≥ 0, max > min, prices ≥ 0).
fn rate() -> impl Strategy<Value = Rate> {
    (
        any::<u128>(),
        prop_oneof![Just(US), Just(HI)],
        prop_oneof![
            Just(RateKind::Flat),
            Just(RateKind::Weight),
            Just(RateKind::Price)
        ],
        0i64..10_000,
        prop::option::of(1i64..10_000),
        0i64..5_000,
        prop::option::of(0i64..20_000),
        "[a-z]{1,3}",
    )
        .prop_map(|(id, zone_id, kind, min, span, price, free, name)| Rate {
            id: Uuid::from_u128(id),
            zone_id,
            name,
            kind,
            min_value: min,
            max_value: span.map(|s| min + s),
            price_minor: price,
            free_over_minor: free,
        })
}

fn cart(sub: i64, w: i64, prov: &str) -> CartSummary {
    CartSummary {
        subtotal: Money::new(sub, Currency::USD),
        weight_g: w,
        country: "US".into(),
        province: prov.into(),
    }
}

proptest! {
    #[test]
    fn quotes_respect_bounds_threshold_and_order(rs in prop::collection::vec(rate(), 0..12),
                                                 sub in 0i64..30_000, w in 0i64..30_000,
                                                 prov in prop_oneof![Just(""), Just("hi"), Just("CA")]) {
        let s = cart(sub, w, prov);
        let q = quote(&s, &zones(), &rs);
        let zone = if prov == "hi" { HI } else { US };
        // exactly the rates of the winning zone whose bounds admit the cart
        let want: usize = rs.iter().filter(|r| r.zone_id == zone && match r.kind {
            RateKind::Flat => true,
            RateKind::Weight => r.min_value <= w && r.max_value.is_none_or(|m| w < m),
            RateKind::Price => r.min_value <= sub && r.max_value.is_none_or(|m| sub < m),
        }).count();
        prop_assert_eq!(q.len(), want);
        for x in &q {
            let r = rs.iter().find(|r| r.id == x.rate_id && r.zone_id == zone).expect("quoted rate exists");
            let free = r.free_over_minor.is_some_and(|t| sub >= t);
            prop_assert_eq!(x.price.amount_minor, if free { 0 } else { r.price_minor });
            prop_assert!(x.price.amount_minor >= 0);
            prop_assert_eq!(x.price.currency, Currency::USD);
        }
        prop_assert!(q.windows(2).all(|p| (p[0].price.amount_minor, &p[0].name) <= (p[1].price.amount_minor, &p[1].name)));
    }

    /// A flat rate's price is non-increasing in subtotal (free-over only ever lowers it).
    #[test]
    fn free_over_never_raises_price(price in 0i64..5_000, t in 0i64..20_000, a in 0i64..30_000, b in 0i64..30_000) {
        let r = vec![Rate { id: Uuid::from_u128(9), zone_id: US, name: "std".into(), kind: RateKind::Flat,
                            min_value: 0, max_value: None, price_minor: price, free_over_minor: Some(t) }];
        let p = |sub| quote(&cart(sub, 0, ""), &zones(), &r)[0].price.amount_minor;
        let (lo, hi) = (a.min(b), a.max(b));
        prop_assert!(p(hi) <= p(lo));
        prop_assert_eq!(p(t), 0);
        if t > 0 { prop_assert_eq!(p(t - 1), price); }
    }

    /// Unknown country → nothing ships.
    #[test]
    fn no_zone_no_quotes(rs in prop::collection::vec(rate(), 0..8), sub in 0i64..10_000) {
        let mut s = cart(sub, 0, "");
        s.country = "FR".into();
        prop_assert!(quote(&s, &zones(), &rs).is_empty());
    }
}
