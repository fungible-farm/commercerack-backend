//! Template rendering per topic (fixtures/cases.json) + transports (stub, file). No network.

use commercerack_events::Topic;
use commercerack_notify::{Mailer, RenderError, format_money, render};
use proptest::prelude::*;
use serde_json::Value;

fn order() -> Value {
    serde_json::from_str(include_str!("fixtures/order.json")).expect("fixture")
}

#[test]
fn cases() {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/cases.json")).expect("cases");
    for c in cases {
        let topic = Topic::parse(c["topic"].as_str().expect("topic")).expect("known topic");
        let got = render(topic, "Demo & Co", &order()).expect("render");
        let Some(e) = got else {
            assert!(c["subject"].is_null(), "{c}");
            continue;
        };
        assert_eq!(e.to, "ada@example.test");
        assert_eq!(Some(e.subject.as_str()), c["subject"].as_str());
        for want in c["text_has"].as_array().expect("text_has") {
            let w = want.as_str().expect("s");
            assert!(e.text.contains(w), "{topic:?}: {w:?} not in\n{}", e.text);
        }
        // HTML is auto-escaped; text is plain
        assert!(!e.html.contains("<script>"), "{}", e.html);
        assert!(e.html.contains("&lt;script&gt;"));
        assert!(e.html.contains("Demo &amp; Co"));
        assert!(e.html.contains("66.00 USD"));
    }
}

#[test]
fn shipped_without_tracking_omits_line() {
    let mut o = order();
    o["events"] = serde_json::json!([]);
    let e = render(Topic::OrderFulfilled, "S", &o)
        .expect("r")
        .expect("some");
    assert!(!e.text.contains("Tracking"));
}

#[test]
fn a_partial_shipment_says_so() {
    let mut o = order();
    o["fulfillment_status"] = "partially_fulfilled".into();
    let e = render(Topic::OrderFulfilled, "S", &o)
        .expect("r")
        .expect("some");
    assert_eq!(e.subject, "S: part of order #1001 has shipped");
    for body in [&e.text, &e.html] {
        assert!(body.contains("Part of order"), "{body}");
        assert!(body.contains("The rest follows separately."), "{body}");
    }
}

#[test]
fn missing_email_is_an_error() {
    let mut o = order();
    o["email"] = Value::Null;
    assert!(matches!(
        render(Topic::OrderCreated, "S", &o),
        Err(RenderError::NoRecipient)
    ));
    o["email"] = " ".into();
    assert!(matches!(
        render(Topic::OrderPaid, "S", &o),
        Err(RenderError::NoRecipient)
    ));
}

#[test]
fn subject_header_injection_is_flattened() {
    let e = render(Topic::OrderCreated, "Evil\r\nBcc: x@y.test", &order())
        .expect("r")
        .expect("e");
    assert!(
        !e.subject.contains('\n') && !e.subject.contains('\r'),
        "{}",
        e.subject
    );
}

#[tokio::test]
async fn stub_transport_records_multipart_with_message_id() {
    let m = Mailer::stub("shop@example.test").expect("mailer");
    let e = render(Topic::OrderCreated, "Demo", &order())
        .expect("r")
        .expect("e");
    m.send(&e, "Demo", "evt-1").await.expect("send");
    let sent = m.sent().await;
    assert_eq!(sent.len(), 1);
    let raw = &sent[0];
    for h in [
        "To: ada@example.test",
        "Message-ID: <evt-1@commercerack>",
        "multipart/alternative",
        "text/html",
    ] {
        assert!(raw.contains(h), "{h} missing:\n{raw}");
    }
    assert!(
        raw.contains("From: Demo <shop@example.test>")
            || raw.contains("From: \"Demo\" <shop@example.test>"),
        "{raw}"
    );
}

#[tokio::test]
async fn file_transport_writes_eml() {
    let dir = std::env::temp_dir().join(format!("crk-mail-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let m = Mailer::from_url(&format!("file://{}", dir.display()), "shop@example.test")
        .expect("mailer");
    let e = render(Topic::OrderPaid, "Demo", &order())
        .expect("r")
        .expect("e");
    m.send(&e, "Demo", "evt-2").await.expect("send");
    let n = std::fs::read_dir(&dir)
        .expect("ls")
        .filter_map(Result::ok)
        .filter(|f| f.path().extension().is_some_and(|x| x == "eml"))
        .count();
    assert_eq!(n, 1);
    std::fs::remove_dir_all(&dir).expect("cleanup");
}

#[tokio::test] // the SMTP pool needs a runtime
async fn mail_url_validation() {
    assert!(Mailer::from_url("smtp://localhost:1025", "a@b.test").is_ok());
    assert!(Mailer::from_url("http://x", "a@b.test").is_err());
    assert!(Mailer::from_url("stub:", "not an address").is_err());
}

proptest! {
    /// Formatting is lossless: digits back to minor units, sign kept, exponent-many decimals.
    #[test]
    fn money_round_trips(amount in any::<i64>(), cur in prop::sample::select(vec!["USD", "JPY", "KWD", "EUR"])) {
        let s = format_money(amount, cur);
        let (num, code) = s.rsplit_once(' ').expect("code");
        prop_assert_eq!(code, cur);
        let decimals = num.split_once('.').map_or(0, |(_, f)| f.len());
        prop_assert_eq!(decimals, match cur { "JPY" => 0, "KWD" => 3, _ => 2 });
        let digits: String = num.chars().filter(char::is_ascii_digit).collect();
        let mag: u64 = digits.parse().expect("digits");
        prop_assert_eq!(mag, amount.unsigned_abs());
        prop_assert_eq!(num.starts_with('-'), amount < 0);
    }
}
