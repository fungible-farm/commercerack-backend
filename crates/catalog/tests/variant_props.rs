//! Property tests for variant generation + validation.

use std::collections::HashSet;

use commercerack_catalog::variants::{generate, title, validate};
use commercerack_catalog::{OptionInput, VariantInput};
use proptest::prelude::*;

/// Up to 3 options, each 1..5 distinct non-empty values.
fn options() -> impl Strategy<Value = Vec<Vec<String>>> {
    prop::collection::vec(prop::collection::hash_set("[A-Za-z0-9]{1,6}", 1..5), 0..=3)
        .prop_map(|o| o.into_iter().map(|s| s.into_iter().collect()).collect())
}

fn inputs(opts: &[Vec<String>]) -> Vec<OptionInput> {
    opts.iter()
        .enumerate()
        .map(|(i, v)| OptionInput {
            name: format!("o{i}"),
            values: v.clone(),
        })
        .collect()
}

fn variant(options: Vec<String>, sku: Option<String>) -> VariantInput {
    let mut v: VariantInput =
        serde_json::from_value(serde_json::json!({"price_minor": 100})).expect("v");
    v.options = options;
    v.sku = sku;
    v
}

proptest! {
    #[test]
    fn generate_is_full_cartesian_product(opts in options()) {
        let g = generate(&opts);
        prop_assert_eq!(g.len(), opts.iter().map(Vec::len).product::<usize>());
        prop_assert_eq!(g.iter().collect::<HashSet<_>>().len(), g.len(), "no duplicate combos");
        for combo in &g {
            prop_assert_eq!(combo.len(), opts.len());
            for (v, values) in combo.iter().zip(&opts) {
                prop_assert!(values.contains(v));
            }
            prop_assert!(!title(combo).is_empty());
        }
    }

    #[test]
    fn generated_variants_validate(opts in options()) {
        let vs: Vec<_> = generate(&opts).into_iter().enumerate()
            .map(|(i, o)| variant(o, Some(format!("SKU-{i}")))).collect();
        prop_assert!(validate(&inputs(&opts), &vs).is_ok());
    }

    /// Duplicating any generated variant, or reusing a SKU, is rejected.
    #[test]
    fn duplicates_rejected(opts in options().prop_filter("needs options", |o| !o.is_empty()), pick in any::<prop::sample::Index>()) {
        let g = generate(&opts);
        let mut vs: Vec<_> = g.iter().cloned().map(|o| variant(o, None)).collect();
        let i = pick.index(vs.len());
        vs.push(variant(g[i].clone(), None));
        prop_assert!(validate(&inputs(&opts), &vs).is_err());
        let mut skus: Vec<_> = g.iter().cloned().map(|o| variant(o, Some("SAME".into()))).collect();
        if skus.len() > 1 {
            prop_assert!(validate(&inputs(&opts), &skus).is_err());
        }
        skus.truncate(1);
        prop_assert!(validate(&inputs(&opts), &skus).is_ok());
    }

    /// A value outside the option's list, or a wrong arity, is rejected.
    #[test]
    fn foreign_value_or_arity_rejected(opts in options().prop_filter("needs options", |o| !o.is_empty())) {
        let mut combo = generate(&opts).remove(0);
        combo[0] = "not-a-value!".into();
        prop_assert!(validate(&inputs(&opts), &[variant(combo.clone(), None)]).is_err());
        combo.pop();
        combo.push("x".into());
        combo.push("y".into());
        prop_assert!(validate(&inputs(&opts), &[variant(combo, None)]).is_err());
    }
}
