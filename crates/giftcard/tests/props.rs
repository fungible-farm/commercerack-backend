//! Gift card pure helpers: code format, normalization, allocation.

use commercerack_giftcard::{allocate, generate_code, hash, last4, normalize};
use proptest::prelude::*;

#[test]
fn codes() {
    let c = generate_code();
    assert_eq!(c.len(), 19);
    assert_eq!(c.matches('-').count(), 3);
    assert!(
        c.chars()
            .all(|ch| ch == '-' || ch.is_ascii_uppercase() || ch.is_ascii_digit())
    );
    assert!(!c.contains(['0', 'O', '1', 'I', 'L']), "{c}");
    assert_ne!(generate_code(), c);
    assert_eq!(normalize(" abcd-efgh ijkl-mnpq "), "ABCDEFGHIJKLMNPQ");
    assert_eq!(hash("abcd-efgh"), hash("ABCDEFGH"));
    assert_ne!(hash("ABCDEFGH"), hash("ABCDEFGJ"));
    assert_eq!(hash("x").len(), 32);
    assert_eq!(last4("abcd-efgh-jkmn-pq23"), "PQ23");
    assert_eq!(last4("ab"), "AB");
    assert_eq!(allocate(1000, &[300, 500, 900]), vec![300, 500, 200]);
    assert_eq!(allocate(0, &[300]), vec![0]);
    assert_eq!(allocate(-5, &[300]), vec![0]);
}

proptest! {
    #[test]
    fn allocation_covers_due_without_overspending(due in -10i64..10_000_000, bs in prop::collection::vec(-10i64..5_000_000, 0..6)) {
        let a = allocate(due, &bs);
        prop_assert_eq!(a.len(), bs.len());
        let total: i64 = a.iter().sum();
        let avail: i64 = bs.iter().map(|b| (*b).max(0)).sum();
        prop_assert_eq!(total, due.max(0).min(avail), "takes exactly what is due, or all there is");
        for (x, b) in a.iter().zip(&bs) {
            prop_assert!(*x >= 0 && *x <= (*b).max(0));
        }
        // greedy in order: a card is only used if every earlier card is exhausted
        for i in 0..a.len() {
            if a[i] > 0 {
                for j in 0..i {
                    prop_assert_eq!(a[j], bs[j].max(0));
                }
            }
        }
    }

    #[test]
    fn normalize_is_idempotent_and_format_free(s in "[a-zA-Z0-9 -]{0,40}") {
        let n = normalize(&s);
        prop_assert_eq!(normalize(&n), n.clone());
        prop_assert!(!n.contains(['-', ' ']));
        prop_assert_eq!(hash(&s), hash(&n));
    }
}
