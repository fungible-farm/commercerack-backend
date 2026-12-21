//! Discount amount rules: fixture cases + properties.

use chrono::{DateTime, Duration, Utc};
use commercerack_discount::{Ineligible, Kind, Rule, amount, eligible_subtotal, normalize};
use proptest::prelude::*;
use serde_json::Value;

fn now() -> DateTime<Utc> {
    DateTime::from_timestamp(1_765_000_000, 0).expect("ts")
}

fn rule(kind: Kind, value: i64) -> Rule {
    Rule {
        kind,
        value,
        min_subtotal_minor: 0,
        usage_limit: None,
        usage_count: 0,
        starts_at: None,
        ends_at: None,
        active: true,
        product_scoped: false,
    }
}

#[test]
fn cases() {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/amount_cases.json")).expect("cases");
    for c in cases {
        let mut r = rule(
            Kind::parse(c["kind"].as_str().expect("kind")).expect("known"),
            c["value"].as_i64().expect("value"),
        );
        r.min_subtotal_minor = c["min"].as_i64().unwrap_or(0);
        r.active = c["active"].as_bool().unwrap_or(true);
        r.product_scoped = c["scoped"].as_bool().unwrap_or(false);
        r.usage_limit = c["limit"].as_i64().map(|l| i32::try_from(l).expect("i32"));
        r.usage_count = c["used"]
            .as_i64()
            .map_or(0, |u| i32::try_from(u).expect("i32"));
        r.starts_at = c["starts_in_s"]
            .as_i64()
            .map(|s| now() + Duration::seconds(s));
        r.ends_at = c["ends_in_s"]
            .as_i64()
            .map(|s| now() + Duration::seconds(s));
        let got = amount(&r, c["subtotal"].as_i64().expect("subtotal"), now());
        match (c["want"].as_i64(), c["err"].as_str()) {
            (Some(w), _) => assert_eq!(got, Ok(w), "{}", c["why"]),
            (_, Some(e)) => {
                let reason = serde_json::to_value(got.expect_err("err")).expect("json")["reason"]
                    .as_str()
                    .expect("reason")
                    .to_owned();
                assert_eq!(reason, e, "{}", c["why"]);
            }
            _ => panic!("case needs want or err: {c}"),
        }
    }
}

/// Product-scoped codes price only the entitled products' lines (fixture ids are stable per letter).
#[test]
fn eligible_cases() {
    let id = |v: &Value| {
        let c = v.as_str().expect("letter").as_bytes()[0];
        uuid::Uuid::from_bytes([c; 16])
    };
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/eligible_cases.json")).expect("cases");
    for c in cases {
        let products: Vec<_> = c["products"]
            .as_array()
            .expect("p")
            .iter()
            .map(id)
            .collect();
        let lines: Vec<_> = c["lines"]
            .as_array()
            .expect("l")
            .iter()
            .map(|l| (id(&l[0]), l[1].as_i64().expect("minor")))
            .collect();
        assert_eq!(
            eligible_subtotal(&products, &lines),
            c["want"].as_i64().expect("want"),
            "{}",
            c["why"]
        );
    }
}

#[test]
fn messages_and_codes() {
    assert_eq!(
        Ineligible::BelowMinimum {
            min_subtotal_minor: 5000
        }
        .to_string(),
        "subtotal must be at least 5000 (minor units)"
    );
    for (i, m) in [
        (Ineligible::Inactive, "discount code is not active"),
        (Ineligible::NotStarted, "discount code is not active yet"),
        (Ineligible::Expired, "discount code has expired"),
        (
            Ineligible::UsageLimitReached,
            "discount code usage limit reached",
        ),
        (
            Ineligible::NoEligibleItems,
            "discount code applies to no item in the cart",
        ),
        (
            Ineligible::AlreadyUsed,
            "discount code already used by this customer",
        ),
        (
            Ineligible::AddressAlreadyUsed,
            "discount code already used for this shipping address",
        ),
    ] {
        assert_eq!(i.to_string(), m);
    }
    assert_eq!(normalize("  summer-10 "), "SUMMER-10");
    for k in [Kind::Percentage, Kind::Fixed] {
        assert_eq!(Kind::parse(k.as_str()), Some(k));
    }
    assert_eq!(Kind::parse("bogus"), None);
}

proptest! {
    #[test]
    fn amount_is_bounded_and_monotone(bps in 1i64..=10_000, fixed in 1i64..10_000_000, s in 0i64..1_000_000_000, extra in 0i64..1_000_000) {
        let p = amount(&rule(Kind::Percentage, bps), s, now()).expect("eligible");
        prop_assert!(0 <= p && p <= s);
        prop_assert_eq!(p, i64::try_from(i128::from(s) * i128::from(bps) / 10_000).expect("fits"));
        prop_assert!(amount(&rule(Kind::Percentage, bps), s + extra, now()).expect("e") >= p, "monotone in subtotal");
        let f = amount(&rule(Kind::Fixed, fixed), s, now()).expect("eligible");
        prop_assert_eq!(f, fixed.min(s));
    }

    #[test]
    fn window_and_limit_gate(offset in -1_000i64..1_000, limit in 1i32..100, used in 0i32..200) {
        let mut r = rule(Kind::Fixed, 100);
        r.starts_at = Some(now() + Duration::seconds(offset));
        prop_assert_eq!(amount(&r, 1000, now()).is_ok(), offset <= 0);
        let mut r = rule(Kind::Fixed, 100);
        r.ends_at = Some(now() + Duration::seconds(offset));
        prop_assert_eq!(amount(&r, 1000, now()).is_ok(), offset > 0);
        let mut r = rule(Kind::Fixed, 100);
        r.usage_limit = Some(limit);
        r.usage_count = used;
        prop_assert_eq!(amount(&r, 1000, now()).is_ok(), used < limit);
    }
}

/// Once-per-customer / once-per-address keys: aliases of one inbox or one street address collide.
#[test]
fn once_keys() {
    let f: Value = serde_json::from_str(include_str!("fixtures/once_keys.json")).expect("fixture");
    for c in f["emails"].as_array().expect("emails") {
        assert_eq!(
            commercerack_discount::email_key(c["in"].as_str().expect("in")),
            c["want"].as_str().expect("want"),
            "{}",
            c["why"]
        );
    }
    for c in f["addresses"].as_array().expect("addresses") {
        let a: commercerack_core::Address =
            serde_json::from_value(c["in"].clone()).expect("address");
        assert_eq!(
            commercerack_discount::address_key(&a).as_deref(),
            c["want"].as_str(),
            "{}",
            c["why"]
        );
    }
}

fn addr(line1: &str, postal_code: &str, country: &str) -> commercerack_core::Address {
    serde_json::from_value(serde_json::json!({
        "line1": line1, "city": "c", "postal_code": postal_code, "country": country
    }))
    .expect("address")
}

/// Review round 4 F4: non-ASCII streets keep their letters (one key per building, not one per
/// postcode), and look-alike / full-width spellings of one street collide.
#[test]
fn address_key_is_unicode_aware() {
    use commercerack_discount::address_key as key;
    let tokyo_a = key(&addr("東京都港区芝公園4-2-8", "105-0011", "JP"));
    let tokyo_b = key(&addr("東京都港区芝公園3-1-1", "105-0011", "JP"));
    assert!(
        tokyo_a.as_deref().is_some_and(|k| k.contains('芝')),
        "{tokyo_a:?}"
    );
    assert_ne!(tokyo_a, tokyo_b, "different buildings, same postcode");
    let lenina_5 = key(&addr("ул. Ленина, 5", "620000", "RU"));
    let lenina_7 = key(&addr("ул. Ленина, 7", "620000", "RU"));
    let pushkina_5 = key(&addr("ул. Пушкина, 5", "620000", "RU"));
    assert!(lenina_5.is_some());
    assert_ne!(lenina_5, lenina_7);
    assert_ne!(lenina_5, pushkina_5);
    assert_eq!(
        lenina_5,
        key(&addr("УЛ ЛЕНИНА 5", "620 000", "ru")),
        "case + punctuation + spacing"
    );
    // Cyrillic а (U+0430) / о (U+043E) in an English street name, full-width digits and letters
    let latin = key(&addr("1 Main Street", "78701", "US"));
    assert_eq!(latin.as_deref(), Some("US|78701|1mainst"));
    assert_eq!(
        key(&addr("1 M\u{430}in Street", "78701", "US")),
        latin,
        "homoglyph"
    );
    assert_eq!(
        key(&addr("１ Ｍａｉｎ Ｓｔｒｅｅｔ", "７８７０１", "ＵＳ")),
        latin,
        "full-width (NFKC)"
    );
    assert_eq!(
        key(&addr("1 Main Str\u{435}\u{435}t", "78701", "US")),
        latin,
        "homoglyph suffix"
    );
    assert_eq!(
        key(&addr("Müller Straße 1", "10115", "DE")),
        key(&addr("MÜLLER STRASSE 1", "10115", "DE")),
        "case fold ß"
    );
    // nothing left of line1 → no key (the code refuses instead of lumping the postcode together)
    assert_eq!(key(&addr(" -- . ", "78701", "US")), None);
}
