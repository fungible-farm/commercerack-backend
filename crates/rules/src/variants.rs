//! Product options and variants: combinations, titles, checks, and what an option edit does to an
//! existing grid. One variant = one value per option, in option order.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

/// Most options a product may have.
pub const MAX_OPTIONS: usize = 3;
/// Most variants a product may have.
pub const MAX_VARIANTS: usize = 100;

/// A product option and its values, e.g. Size: S, M, L.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Axis {
    pub name: String,
    pub values: Vec<String>,
}

/// The part of a variant the rules look at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    /// One value per axis, in axis order.
    pub options: Vec<String>,
    #[serde(default)]
    pub sku: Option<String>,
}

/// A variant of the grid after an option edit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    pub options: Vec<String>,
    /// Index of the old row it continues; `None` = a new variant.
    pub row: Option<usize>,
}

/// All combinations of option values, in option order.
/// `generate(&[["S","M"],["Red"]])` → `[["S","Red"],["M","Red"]]`.
#[must_use]
pub fn generate(options: &[Vec<String>]) -> Vec<Vec<String>> {
    options.iter().fold(vec![vec![]], |acc, values| {
        acc.iter()
            .flat_map(|prefix| {
                values.iter().map(move |v| {
                    let mut c = prefix.clone();
                    c.push(v.clone());
                    c
                })
            })
            .collect()
    })
}

/// Title from option values: `["Red","L"]` → `"Red / L"`, `[]` → `"Default"`.
#[must_use]
pub fn title(values: &[String]) -> String {
    if values.is_empty() {
        "Default".into()
    } else {
        values.join(" / ")
    }
}

/// Options have unique names and values.
///
/// # Errors
/// What is wrong, for people.
pub fn check_axes(axes: &[Axis]) -> Result<(), String> {
    if axes.len() > MAX_OPTIONS {
        return Err(format!("at most {MAX_OPTIONS} options"));
    }
    let mut names = HashSet::new();
    for a in axes {
        if a.name.trim().is_empty() {
            return Err("an option needs a name".into());
        }
        if !names.insert(a.name.to_lowercase()) {
            return Err(format!("duplicate option {}", a.name));
        }
        let mut seen = HashSet::new();
        if a.values.is_empty()
            || a.values
                .iter()
                .any(|v| v.trim().is_empty() || !seen.insert(v.as_str()))
        {
            return Err(format!("option {} has empty or duplicate values", a.name));
        }
    }
    Ok(())
}

/// [`check_axes`]; every variant names exactly one value per option; no two variants share a
/// combination; SKUs unique within the product.
///
/// # Errors
/// What is wrong, for people.
pub fn validate(axes: &[Axis], rows: &[Row]) -> Result<(), String> {
    check_axes(axes)?;
    if rows.is_empty() {
        return Err("a product needs at least one variant".into());
    }
    if rows.len() > MAX_VARIANTS {
        return Err(format!("at most {MAX_VARIANTS} variants"));
    }
    if axes.is_empty() && rows.len() > 1 {
        return Err("multiple variants require options".into());
    }
    let mut combos = HashSet::new();
    let mut skus = HashSet::new();
    for r in rows {
        if r.options.len() != axes.len() {
            return Err(format!("variant needs {} option values", axes.len()));
        }
        for (a, val) in axes.iter().zip(&r.options) {
            if !a.values.contains(val) {
                return Err(format!("{val} is not a value of option {}", a.name));
            }
        }
        if !combos.insert(&r.options) {
            return Err(format!("duplicate variant {}", title(&r.options)));
        }
        if let Some(s) = &r.sku
            && !skus.insert(s)
        {
            return Err(format!("duplicate sku {s}"));
        }
    }
    Ok(())
}

/// The grid after options change from `before` to `after` (matched by name; rename in `before` and
/// `rows` first). An old variant keeps its row where its values still exist. With an option added, it
/// becomes the variant with that option's first value; with one removed, the first of the variants that
/// now coincide stays. A combination the merchant had deleted does not come back.
#[must_use]
pub fn regrid(before: &[Axis], rows: &[Vec<String>], after: &[Axis]) -> Vec<Cell> {
    // for each new axis: its position in `before`
    let old: Vec<Option<usize>> = after
        .iter()
        .map(|a| before.iter().position(|b| b.name == a.name))
        .collect();
    let values: Vec<Vec<String>> = after.iter().map(|a| a.values.clone()).collect();
    generate(&values)
        .into_iter()
        .filter_map(|options| {
            // the values this combination has on axes that existed before
            let kept: Vec<(usize, &String)> = old
                .iter()
                .zip(&options)
                .filter_map(|(o, v)| o.map(|o| (o, v)))
                .collect();
            let known = kept.iter().all(|(o, v)| before[*o].values.contains(v));
            let row = rows
                .iter()
                .position(|r| kept.iter().all(|(o, v)| r.get(*o) == Some(*v)));
            if known && row.is_none() {
                return None; // deleted earlier
            }
            let first = old
                .iter()
                .zip(&options)
                .zip(after)
                .all(|((o, v), a)| o.is_some() || a.values.first() == Some(v));
            Some(Cell {
                row: row.filter(|_| first),
                options,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axis(name: &str, values: &[&str]) -> Axis {
        Axis {
            name: name.into(),
            values: values.iter().map(|v| (*v).to_owned()).collect(),
        }
    }

    fn row(options: &[&str], sku: Option<&str>) -> Row {
        Row {
            options: options.iter().map(|v| (*v).to_owned()).collect(),
            sku: sku.map(str::to_owned),
        }
    }

    /// `S/Red←0` = continues row 0, `S/Red` = new.
    fn grid(before: &[Axis], rows: &[&[&str]], after: &[Axis]) -> Vec<String> {
        let rows: Vec<Vec<String>> = rows.iter().map(|r| row(r, None).options).collect();
        regrid(before, &rows, after)
            .into_iter()
            .map(|c| match c.row {
                Some(i) => format!("{}←{i}", c.options.join("/")),
                None => c.options.join("/"),
            })
            .collect()
    }

    #[test]
    fn generate_is_cartesian() {
        let o = [
            axis("", &["S", "M"]).values,
            axis("", &["Red", "Blue"]).values,
        ];
        let g: Vec<String> = generate(&o).iter().map(|c| title(c)).collect();
        assert_eq!(g, ["S / Red", "S / Blue", "M / Red", "M / Blue"]);
        assert_eq!(generate(&[]), vec![Vec::<String>::new()]);
        assert_eq!(title(&[]), "Default");
    }

    #[test]
    fn validate_names_the_cause() {
        let size = axis("Size", &["S", "M"]);
        let many: Vec<String> = (0..=MAX_VARIANTS).map(|i| i.to_string()).collect();
        let wide = Axis {
            name: "N".into(),
            values: many.clone(),
        };
        let wide_rows: Vec<Row> = many.iter().map(|v| row(&[v], None)).collect();
        assert!(validate(std::slice::from_ref(&wide), &wide_rows[1..]).is_ok());
        let four: Vec<Axis> = ["a", "b", "c", "d"].map(|n| axis(n, &["x"])).to_vec();
        assert!(check_axes(&four[..3]).is_ok());
        for (axes, rows, want) in [
            (vec![], vec![row(&[], None)], None),
            (
                vec![size.clone()],
                vec![row(&["S"], Some("A")), row(&["M"], Some("B"))],
                None,
            ),
            (
                vec![size.clone()],
                vec![row(&["S"], None), row(&["M"], None)],
                None,
            ),
            (vec![], vec![], Some("at least one variant")),
            (
                vec![],
                vec![row(&[], None), row(&[], None)],
                Some("require options"),
            ),
            (vec![wide], wide_rows, Some("at most 100 variants")),
            (four, vec![row(&["x"; 4], None)], Some("at most 3 options")),
            (
                vec![axis(" ", &["S"])],
                vec![row(&["S"], None)],
                Some("needs a name"),
            ),
            (
                vec![axis("Size", &[])],
                vec![row(&["S"], None)],
                Some("empty or duplicate values"),
            ),
            (
                vec![axis("Size", &[" "])],
                vec![row(&[" "], None)],
                Some("empty or duplicate values"),
            ),
            (
                vec![axis("Size", &["S", "S"])],
                vec![row(&["S"], None)],
                Some("empty or duplicate values"),
            ),
            (
                vec![size.clone(), axis("size", &["L"])],
                vec![row(&["S", "L"], None)],
                Some("duplicate option size"),
            ),
            (
                vec![size.clone()],
                vec![row(&[], None)],
                Some("needs 1 option values"),
            ),
            (
                vec![size.clone()],
                vec![row(&["XL"], None)],
                Some("XL is not a value of option Size"),
            ),
            (
                vec![size.clone()],
                vec![row(&["S"], None), row(&["S"], None)],
                Some("duplicate variant S"),
            ),
            (
                vec![size],
                vec![row(&["S"], Some("A")), row(&["M"], Some("A"))],
                Some("duplicate sku A"),
            ),
        ] {
            match (validate(&axes, &rows), want) {
                (Ok(()), None) => {}
                (Err(e), Some(w)) => assert!(e.contains(w), "{e} / {w}"),
                (got, want) => panic!("{axes:?}: {got:?}, want {want:?}"),
            }
        }
    }

    #[test]
    fn regrid_keeps_what_still_exists() {
        let size = axis("Size", &["S", "M"]);
        let color = axis("Color", &["Red", "Blue"]);
        // first option on a plain product: its only variant becomes the first value
        assert_eq!(grid(&[], &[&[]], std::slice::from_ref(&size)), ["S←0", "M"]);
        // a value added, removed, reordered
        let s = std::slice::from_ref(&size);
        assert_eq!(
            grid(s, &[&["S"], &["M"]], &[axis("Size", &["S", "M", "L"])]),
            ["S←0", "M←1", "L"]
        );
        assert_eq!(grid(s, &[&["S"], &["M"]], &[axis("Size", &["M"])]), ["M←1"]);
        assert_eq!(
            grid(s, &[&["S"], &["M"]], &[axis("Size", &["M", "S"])]),
            ["M←1", "S←0"]
        );
        // an option added: old variants take its first value
        assert_eq!(
            grid(s, &[&["S"], &["M"]], &[size.clone(), color.clone()]),
            ["S/Red←0", "S/Blue", "M/Red←1", "M/Blue"]
        );
        // an option removed: the first of the variants that coincide stays
        let both = [size.clone(), color.clone()];
        let full: [&[&str]; 4] = [&["S", "Red"], &["S", "Blue"], &["M", "Red"], &["M", "Blue"]];
        assert_eq!(grid(&both, &full, s), ["S←0", "M←2"]);
        // options swapped
        assert_eq!(
            grid(&both, &full, &[color.clone(), size]),
            ["Red/S←0", "Red/M←2", "Blue/S←1", "Blue/M←3"]
        );
    }

    #[test]
    fn regrid_does_not_bring_back_deleted_variants() {
        let both = [axis("Size", &["S", "M"]), axis("Color", &["Red", "Blue"])];
        let after = [axis("Size", &["S", "M", "L"]), both[1].clone()];
        // M / Blue was deleted: it stays away, L gets both colors
        assert_eq!(
            grid(
                &both,
                &[&["S", "Red"], &["S", "Blue"], &["M", "Red"]],
                &after
            ),
            ["S/Red←0", "S/Blue←1", "M/Red←2", "L/Red", "L/Blue"]
        );
    }
}
