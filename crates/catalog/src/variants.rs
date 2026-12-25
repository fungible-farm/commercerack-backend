//! Variant/option input: checks from `commercerack-rules` (shared with the browser), and handles.

use commercerack_core::Error;
use commercerack_rules::variants::{self as rules, Axis, Row};
pub use commercerack_rules::variants::{generate, title};

use crate::{OptionInput, VariantInput};

/// [`rules::validate`] for API input.
pub fn validate(options: &[OptionInput], variants: &[VariantInput]) -> Result<(), Error> {
    let axes: Vec<Axis> = options
        .iter()
        .map(|o| Axis {
            name: o.name.clone(),
            values: o.values.clone(),
        })
        .collect();
    let rows: Vec<Row> = variants
        .iter()
        .map(|v| Row {
            options: v.options.clone(),
            sku: v.sku.clone(),
        })
        .collect();
    rules::validate(&axes, &rows).map_err(Error::invalid)
}

/// Normalise a handle or derive one from the title. `handle_for(None, "Blue Shirt!")` → `"blue-shirt"`.
pub fn handle_for(handle: Option<&str>, title: &str) -> Result<String, Error> {
    let h = slug::slugify(handle.unwrap_or(title));
    if h.is_empty() {
        Err(Error::invalid("handle is empty"))
    } else {
        Ok(h)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[derive(serde::Deserialize)]
    struct Case {
        name: String,
        options: Vec<OptionInput>,
        variants: Vec<VariantInput>,
        ok: bool,
    }

    #[test]
    fn validation_cases_from_fixture() {
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("../tests/fixtures/variant_validation.json"))
                .expect("fixture");
        assert!(cases.len() >= 6);
        for c in cases {
            assert_eq!(
                validate(&c.options, &c.variants).is_ok(),
                c.ok,
                "{}",
                c.name
            );
        }
    }

    #[test]
    fn generate_is_cartesian() {
        let o = vec![
            vec!["S".into(), "M".into(), "L".into()],
            vec!["Red".into(), "Blue".into()],
        ];
        let g = generate(&o);
        assert_eq!(g.len(), 6);
        assert_eq!(g[0], ["S", "Red"]);
        assert_eq!(g[5], ["L", "Blue"]);
        assert_eq!(g.iter().collect::<HashSet<_>>().len(), 6);
        assert_eq!(generate(&[]), vec![Vec::<String>::new()]);
    }

    #[test]
    fn generated_variants_always_validate() {
        // property: any cartesian product of distinct values is valid input
        for (a, b) in [(1, 1), (2, 3), (5, 4), (10, 10)] {
            let options = vec![
                OptionInput {
                    name: "A".into(),
                    values: (0..a).map(|i| format!("a{i}")).collect(),
                },
                OptionInput {
                    name: "B".into(),
                    values: (0..b).map(|i| format!("b{i}")).collect(),
                },
            ];
            let vals: Vec<Vec<String>> = options.iter().map(|o| o.values.clone()).collect();
            let variants: Vec<VariantInput> = generate(&vals)
                .into_iter()
                .map(|options| {
                    serde_json::from_value(
                        serde_json::json!({"price_minor": 100, "options": options}),
                    )
                    .expect("v")
                })
                .collect();
            assert_eq!(variants.len(), a * b);
            assert!(validate(&options, &variants).is_ok());
        }
    }

    #[test]
    fn several_variants_without_options_name_the_cause() {
        let v: VariantInput =
            serde_json::from_value(serde_json::json!({"price_minor": 1})).expect("v");
        let err = validate(&[], &[v.clone(), v.clone()]).expect_err("two defaults");
        assert!(err.to_string().contains("require options"), "{err}");
        assert!(validate(&[], &[v]).is_ok());
    }

    #[test]
    fn titles_and_handles() {
        assert_eq!(title(&["Red".into(), "L".into()]), "Red / L");
        assert_eq!(title(&[]), "Default");
        assert_eq!(handle_for(None, "Blue Shirt!").expect("h"), "blue-shirt");
        assert_eq!(handle_for(Some("My Handle"), "x").expect("h"), "my-handle");
        assert!(handle_for(None, "!!!").is_err());
    }
}
