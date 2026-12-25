use std::fmt::Write;

use proptest::prelude::*;

use super::*;

fn ok(d: Dataset, file: &str) -> Checked {
    check(d, file, 2).expect("readable")
}

/// `line column: message` of every problem.
fn problems(d: Dataset, file: &str) -> Vec<String> {
    ok(d, file)
        .errors
        .iter()
        .map(|e| format!("{} {}: {}", e.line, e.column, e.message))
        .collect()
}

fn products(file: &str) -> Vec<ProductRecord> {
    let c = ok(Dataset::Products, file);
    assert_eq!(c.errors, []);
    c.units
        .into_iter()
        .map(|u| match u.record {
            Record::Product(p) => p,
            r => panic!("{r:?}"),
        })
        .collect()
}

fn customers(file: &str) -> Vec<CustomerRecord> {
    let c = ok(Dataset::Customers, file);
    assert_eq!(c.errors, []);
    c.units
        .into_iter()
        .map(|u| match u.record {
            Record::Customer(p) => p,
            r => panic!("{r:?}"),
        })
        .collect()
}

#[test]
fn dataset_names_round_trip() {
    for d in [
        Dataset::Products,
        Dataset::Stock,
        Dataset::Customers,
        Dataset::Orders,
    ] {
        assert_eq!(Dataset::parse(d.as_str()), Some(d));
        assert!(d.required().iter().all(|c| d.columns().contains(c)));
    }
    assert_eq!(Dataset::parse("staff"), None);
}

#[test]
fn a_file_that_cannot_be_used() {
    let bad = |file: &str| check(Dataset::Customers, file, 2).expect_err("refused");
    assert_eq!(bad(""), "the file is empty");
    assert_eq!(bad("name\nAda"), "the column email is missing");
    assert_eq!(
        bad("email,Email\na@b.test,a@b.test"),
        "the column email is there twice"
    );
    assert_eq!(bad("e\0m\0a\0"), "this is not a CSV file in UTF-8");
}

#[test]
fn rows_are_counted_and_bounded() {
    let file = |n: usize| {
        let mut f = "number,tracking\n".to_owned();
        for i in 0..n {
            writeln!(f, "{i},T").expect("write");
        }
        f
    };
    let full = ok(Dataset::Orders, &file(MAX_ROWS));
    assert_eq!((full.rows, full.units.len()), (MAX_ROWS, MAX_ROWS));
    assert!(check(Dataset::Orders, &file(MAX_ROWS + 1), 2).is_err());
}

#[test]
fn headers_and_delimiters_as_spreadsheets_write_them() {
    let want = customers("email,phone\na@b.test,\"1, 2\"\n");
    assert_eq!(want[0].phone.as_deref(), Some("1, 2"));
    assert_eq!(want[0].first_name, None, "no such column");
    assert_eq!(
        customers("\u{feff} Phone ;EMAIL\r\n1, 2;a@b.test\r\n"),
        want
    );
    assert_eq!(customers("email\tphone\na@b.test\t1, 2"), want);

    let c = ok(Dataset::Customers, "email,Shoe size,,phone\na@b.test,42,,1");
    assert_eq!(c.ignored, ["Shoe size"]);
    assert_eq!(c.rows, 1);
}

#[test]
fn lines_are_those_of_the_file() {
    let file =
        "email,first_name,phone\n\"a@b.test\",\"two\nlines\",1\n,,\nno,,\nx@b.test,\n,Ada,\n";
    let c = ok(Dataset::Customers, file);
    assert_eq!(c.rows, 4, "the empty row does not count");
    assert_eq!(c.units.iter().map(|u| u.line).collect::<Vec<_>>(), [2]);
    assert_eq!(
        problems(Dataset::Customers, file),
        [
            "5 email: an email address",
            "6 : 2 cells, but the header has 3",
            "7 email: an email address",
        ]
    );
}

#[test]
fn customers_are_checked() {
    let c = customers(
        "email,first_name,last_name,phone,accepts_marketing,tags\n Ada@Example.TEST ,Ada,,'+61 4,YES,\"vip, wholesale,vip\"\nb@b.test,,,,,\n",
    );
    assert_eq!(
        c[0],
        CustomerRecord {
            email: "ada@example.test".into(),
            first_name: Some("Ada".into()),
            last_name: Some(String::new()),
            phone: Some("+61 4".into()),
            accepts_marketing: Some(true),
            tags: Some(vec!["vip".into(), "wholesale".into()]),
        }
    );
    assert_eq!((c[1].accepts_marketing, &c[1].tags), (None, &Some(vec![])));

    let one = |column: &str, cell: &str| {
        problems(
            Dataset::Customers,
            &format!("email,{column}\na@b.test,\"{cell}\"\n"),
        )
    };
    let tags = |n: usize| {
        (0..n)
            .map(|i| format!("t{i}"))
            .collect::<Vec<_>>()
            .join(",")
    };
    assert_eq!(one("tags", &tags(20)), [] as [String; 0]);
    assert_eq!(one("tags", &tags(21)).len(), 1);
    assert_eq!(one("tags", &"x".repeat(40)), [] as [String; 0]);
    assert_eq!(one("tags", &"x".repeat(41)).len(), 1);
    assert_eq!(one("first_name", &"é".repeat(200)), [] as [String; 0]);
    assert_eq!(
        one("first_name", &"é".repeat(201)),
        ["2 first_name: at most 200 characters"]
    );
    assert_eq!(
        one("accepts_marketing", "maybe"),
        ["2 accepts_marketing: yes or no"]
    );
    for (cell, want) in [
        ("true", true),
        ("1", true),
        ("no", false),
        ("False", false),
        ("0", false),
    ] {
        let got = customers(&format!("email,accepts_marketing\na@b.test,{cell}\n"));
        assert_eq!(got[0].accepts_marketing, Some(want), "{cell}");
    }
}

#[test]
fn email_addresses() {
    for (email, valid) in [
        ("a@b.test", true),
        ("@b.test", false),
        ("a@", false),
        ("a@b@c.test", false),
        ("a b@c.test", false),
        ("ab.test", false),
    ] {
        let found = ok(Dataset::Customers, &format!("email\n{email}\n"));
        assert_eq!(found.errors.is_empty(), valid, "{email}");
    }
    assert_eq!(
        problems(Dataset::Customers, "email\na@b.test\nA@b.test\n"),
        ["3 email: already on line 2"]
    );
}

#[test]
fn stock_is_checked() {
    let c = ok(
        Dataset::Stock,
        "sku,available,location,variant_id\nTEA,5,,\nTEA,-2, Shed ,\nTEA,1,,ABC\n",
    );
    assert_eq!(c.errors, []);
    let r = |sku: &str, location: &str, id: &str, available| {
        Record::Stock(StockRecord {
            variant_id: id.into(),
            sku: sku.into(),
            location: location.into(),
            available,
        })
    };
    let records: Vec<Record> = c.units.into_iter().map(|u| u.record).collect();
    assert_eq!(
        records,
        [
            r("TEA", "", "", 5),
            r("TEA", "Shed", "", -2),
            r("TEA", "", "abc", 1)
        ]
    );
    assert_eq!(
        problems(
            Dataset::Stock,
            "sku,available,location\nTEA,1,Shed\nTEA,2,shed\n,1,\nMUG,,\nMUG,1.5,\nMUG,99999999999,\n"
        ),
        [
            "3 sku: already on line 2",
            "4 sku: a SKU or a variant_id is needed",
            "5 available: a whole number",
            "6 available: a whole number",
            "7 available: a whole number",
        ]
    );
}

#[test]
fn shipments_are_checked() {
    let c = ok(
        Dataset::Orders,
        "number,tracking,carrier,total\n1001, AB1 ,Post,9.00\n1002,,,9.00\n",
    );
    assert_eq!((c.errors.len(), c.ignored.len()), (0, 0));
    assert_eq!(
        c.units[0].record,
        Record::Shipment(ShipmentRecord {
            number: 1001,
            tracking: "AB1".into(),
            carrier: "Post".into()
        })
    );
    assert_eq!(
        problems(Dataset::Orders, "number,tracking\n,A\n5,A\n5,B\n"),
        ["2 number: a whole number", "4 number: already on line 3"]
    );
}

#[test]
fn rows_of_a_product_are_one_unit() {
    let p = products(
        "handle,title,status,tags,option1_name,option1_value,sku,price,compare_at_price,weight_g,track_inventory\n\
         Tea,Tea,Active,\"hot,\"\"a, b\"\"\",Size,Small,T-S,19.90,25,100,yes\n\
         mug,Mug,,,,,,5,,,no\n\
         tea,,,,,Large,,30.00,,0,\n",
    );
    assert_eq!(p.len(), 2, "rows of a product need not be together");
    assert_eq!(p[0].handle, "tea");
    assert_eq!(p[0].title.as_deref(), Some("Tea"));
    assert_eq!(p[0].status.as_deref(), Some("active"));
    assert_eq!(p[0].tags, Some(vec!["hot".to_owned(), "a, b".to_owned()]));
    assert_eq!(p[0].vendor, None);
    assert_eq!(p[0].options, ["Size"]);
    assert_eq!(
        p[0].variants[0],
        VariantRecord {
            line: 2,
            options: vec!["Small".into()],
            sku: Some("T-S".into()),
            barcode: None,
            price_minor: Some(1990),
            compare_at_minor: Some(2500),
            weight_g: Some(100),
            track_inventory: Some(true),
            allow_backorder: None,
        }
    );
    let large = &p[0].variants[1];
    assert_eq!((large.line, large.sku.as_deref()), (4, Some("")));
    assert_eq!((large.compare_at_minor, large.weight_g), (Some(0), Some(0)));
    assert_eq!((p[1].status.as_deref(), p[1].variants.len()), (None, 1));

    let p = products(
        "handle,description,vendor,product_type,seo_title,seo_description\nred-tea-2, D ,V,T,ST,SD\n",
    );
    let text = |s: &Option<String>| s.clone().unwrap_or_default();
    assert_eq!(
        [
            &p[0].description,
            &p[0].vendor,
            &p[0].product_type,
            &p[0].seo_title,
            &p[0].seo_description
        ]
        .map(text),
        [" D ", "V", "T", "ST", "SD"]
    );

    // only what the file has
    let p = products("handle\ntea\n");
    assert_eq!(
        p[0].variants,
        [VariantRecord {
            line: 2,
            ..VariantRecord::default()
        }]
    );
}

#[test]
fn product_rows_are_checked() {
    let one = |columns: &str, cells: &str| {
        problems(
            Dataset::Products,
            &format!("handle,{columns}\ntea,{cells}\n"),
        )
    };
    assert_eq!(one("title", "\" \""), ["2 title: a title is needed"]);
    assert_eq!(
        one("status", "live"),
        ["2 status: draft, active or archived"]
    );
    assert_eq!(one("price", ""), ["2 price: a price is needed"]);
    assert_eq!(one("price", "1.999"), ["2 price: at most 2 decimals"]);
    assert_eq!(one("weight_g", "-1"), ["2 weight_g: zero or more"]);
    assert_eq!(one("weight_g", "0"), [] as [String; 0]);
    assert_eq!(
        one("option1_name,option1_value", "Size,"),
        ["2 option1_value: a value is needed for this option"]
    );
    assert_eq!(
        one("option1_name,option1_value", ",Small"),
        ["2 option1_name: an option needs a name, from option1 on"]
    );
    assert_eq!(
        problems(
            Dataset::Products,
            "handle,vendor\nred tea,\n,x\ntea,Ada\ntea,Bob\n"
        ),
        [
            "2 handle: letters, digits and hyphens, like red-tea",
            "3 handle: letters, digits and hyphens, like red-tea",
            "5 vendor: differs from line 4",
        ]
    );
    assert_eq!(
        problems(
            Dataset::Products,
            "handle,option1_name,option1_value,sku\ntea,Size,S,A\ntea,,S,B\ntea,,M,A\ntea,,L,\ntea,,XL,\n"
        ),
        [
            "3 handle: this product already has a variant with these options",
            "4 sku: already on line 2",
        ]
    );
}

#[test]
fn a_product_with_a_bad_row_is_left_out_whole() {
    let c = ok(
        Dataset::Products,
        "handle,option1_name,option1_value,price\ntea,Size,S,1\ntea,,M,x\nmug,,,2\n",
    );
    assert_eq!((c.rows, c.errors.len(), c.units.len()), (3, 1, 1));
    assert_eq!(c.units[0].line, 4);
}

#[test]
fn a_product_has_at_most_100_variants() {
    let file = |n: usize| {
        let mut f = "handle,option1_name,option1_value\n".to_owned();
        for i in 0..n {
            writeln!(f, "tea,Size,{i}").expect("write");
        }
        f
    };
    assert_eq!(problems(Dataset::Products, &file(100)), [] as [String; 0]);
    assert_eq!(
        problems(Dataset::Products, &file(101)),
        ["2 handle: a product has at most 100 variants"]
    );
}

#[test]
fn formulas_are_written_as_text() {
    for s in ["=1+1", "+61 4", "-", "@x", "\tx", "\rx", "'=1", "''+"] {
        assert_eq!(text(s), format!("'{s}"));
        assert_eq!(unguard(&text(s)), s);
    }
    for s in ["", "tea", "'tis", "a=b", "'"] {
        assert_eq!(text(s), s);
        assert_eq!(unguard(s), s);
    }
}

#[test]
fn amounts() {
    for (minor, exponent, s) in [
        (1999, 2, "19.99"),
        (5, 2, "0.05"),
        (0, 2, "0.00"),
        (-150, 2, "-1.50"),
        (500, 0, "500"),
        (1234, 3, "1.234"),
    ] {
        assert_eq!(amount(minor, exponent), s);
        if minor >= 0 {
            assert_eq!(parse_amount(s, exponent), Ok(minor));
        }
    }
    assert_eq!(parse_amount("19", 2), Ok(1900));
    assert_eq!(parse_amount("19.9", 2), Ok(1990));
    for bad in ["", ".5", "5.", "$5", "1,5", "-5", "1.2.3", "5.x", "x.5"] {
        assert!(parse_amount(bad, 2).is_err(), "{bad}");
    }
    assert_eq!(parse_amount("5.001", 2), Err("at most 2 decimals".into()));
    assert!(parse_amount("5.0", 0).is_err());
    assert!(parse_amount("99999999999999999999", 2).is_err());
}

#[test]
fn lines_and_lists() {
    assert_eq!(line(&["a", "b, c", "d\"e", ""]), "a,\"b, c\",\"d\"\"e\",\n");
    assert_eq!(list(&[]), "");
    assert_eq!(list(&["a".into(), "b, c".into()]), "a,\"b, c\"");
    assert_eq!((yes_no(true), yes_no(false)), ("yes", "no"));
}

proptest! {
    /// What an export writes, an import reads back.
    #[test]
    fn cells_round_trip(first in "\\PC{0,20}", note in "['=+@a\n\r,;\" -]{0,8}", tags in proptest::collection::hash_set("[a-z=',\"]{1,6}[a-z]", 0..5)) {
        let tags: Vec<String> = tags.into_iter().collect();
        let file = line(&["email", "first_name", "last_name", "tags"])
            + &line(&["a@b.test".to_owned(), text(&first), text(&note), text(&list(&tags))]);
        let got = customers(&file);
        prop_assert_eq!(got[0].first_name.as_deref(), Some(first.as_str()));
        prop_assert_eq!(got[0].last_name.as_deref(), Some(note.as_str()));
        prop_assert_eq!(got[0].tags.as_ref(), Some(&tags));
    }
}
