//! Template rendering per topic (fixtures/cases.json) + what SES is sent (wiremock). No network.

use base64::Engine;
use commercerack_events::Topic;
use commercerack_notify::render::{EMAILS, default_wording, sample_order, template_for};
use commercerack_notify::{
    Mailer, RenderError, Sender, Wording, format_money, render, render_with,
};
use proptest::prelude::*;
use serde_json::{Value, json};
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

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
        render(Topic::EmailConfirmation, "S", &o),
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
    let e = render(Topic::EmailConfirmation, "Evil\r\nBcc: x@y.test", &order())
        .expect("r")
        .expect("e");
    assert!(
        !e.subject.contains('\n') && !e.subject.contains('\r'),
        "{}",
        e.subject
    );
}

/// What reaches SES: the shop's tenant and configuration set, the event as tags, and the whole message.
#[tokio::test]
async fn ses_gets_the_tenant_the_event_and_the_message() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v2/email/outbound-emails"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"MessageId": "ses-1"})))
        .mount(&server)
        .await;
    let mailer = Mailer::new(ses(&server));
    let mut e = render(Topic::EmailConfirmation, "Demo", &order())
        .expect("r")
        .expect("e");
    e.reply_to = Some("help@example.test".into());
    let sender = Sender {
        shop_id: Uuid::from_u128(7),
        shop_name: "Café \"Demo\"",
        from: "orders@shop.test",
        event_id: Uuid::from_u128(9),
        topic: Topic::EmailConfirmation,
    };
    assert_eq!(mailer.send(&e, &sender).await.expect("send"), "ses-1");

    let sent = &server.received_requests().await.expect("requests")[0];
    let body: Value = sent.body_json().expect("json");
    let tenant = "crk-00000000-0000-0000-0000-000000000007";
    assert_eq!(body["TenantName"], tenant);
    assert_eq!(body["ConfigurationSetName"], tenant);
    assert_eq!(
        body["EmailTags"],
        json!([
            {"Name": "event_id", "Value": "00000000-0000-0000-0000-000000000009"},
            {"Name": "topic", "Value": "email_order_confirmation"},
        ])
    );
    let raw = base64::engine::general_purpose::STANDARD
        .decode(body["Content"]["Raw"]["Data"].as_str().expect("raw"))
        .expect("base64");
    let raw = String::from_utf8(raw).expect("ascii");
    for h in [
        "To: ada@example.test",
        "Reply-To: help@example.test",
        "<orders@shop.test>",
        "multipart/alternative",
        "text/html",
    ] {
        assert!(raw.contains(h), "{h} missing:\n{raw}");
    }
    assert!(raw.is_ascii(), "a shop name with accents is encoded");
}

#[tokio::test]
async fn a_refusal_by_ses_is_an_error_that_says_why() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(400)
                .insert_header("x-amzn-errortype", "SendingPausedException")
                .set_body_json(json!({"message": "tenant paused"})),
        )
        .mount(&server)
        .await;
    let e = render(Topic::OrderPaid, "Demo", &order())
        .expect("r")
        .expect("e");
    let sender = |from| Sender {
        shop_id: Uuid::nil(),
        shop_name: "Demo",
        from,
        event_id: Uuid::nil(),
        topic: Topic::OrderPaid,
    };
    let mailer = Mailer::new(ses(&server));
    let err = mailer.send(&e, &sender("a@b.test")).await.expect_err("no");
    assert!(err.to_string().contains("tenant paused"), "{err}");
    let err = mailer.send(&e, &sender("nonsense")).await.expect_err("no");
    assert!(err.to_string().starts_with("address:"), "{err}");
}

/// A resent email reads the same as the first one.
#[test]
fn resends_use_the_same_template() {
    assert_eq!(
        render(Topic::OrderFulfilled, "Demo", &order()).expect("first"),
        render(Topic::ResendShipped, "Demo", &order()).expect("again")
    );
}

/// Anyone can place an order with somebody else's address.
#[test]
fn an_order_alone_sends_no_email() {
    let mail = render(Topic::OrderCreated, "Demo", &order()).expect("render");
    assert_eq!(mail, None);
}

fn ses(server: &MockServer) -> aws_sdk_sesv2::Client {
    use aws_sdk_sesv2::config::{BehaviorVersion, Credentials, Region};
    let conf = aws_sdk_sesv2::Config::builder()
        .behavior_version(BehaviorVersion::latest())
        .region(Region::new("ap-southeast-2"))
        .credentials_provider(Credentials::new("a", "b", None, None, "test"))
        .endpoint_url(server.uri())
        .http_client(aws_smithy_http_client::Builder::new().build_http())
        .build();
    aws_sdk_sesv2::Client::from_conf(conf)
}

fn own(subject: &str, message: &str) -> Result<(String, String, String), RenderError> {
    let w = Wording {
        subject: subject.into(),
        message: message.into(),
    };
    let e = render_with(Topic::OrderFulfilled, "Demo & Co", &order(), Some(&w))?.expect("mail");
    Ok((e.subject, e.text, e.html))
}

#[test]
fn a_shop_uses_its_own_words() {
    let (subject, text, html) = own(
        "{{ shop.name }}\r\nBcc: x@y.test {{ order.number }}",
        "Dear <b>{{ order.lines[0].title }}</b>,\r\nit is {{ order.total|money }}.\r\n\r\nTrack: {{ tracking }}",
    )
    .expect("own");
    assert_eq!(subject, "Demo & Co  Bcc: x@y.test 1001");
    assert!(text.contains("it is 66.00 USD.\n\nTrack: 1Z999AA10123456784"));
    assert!(text.contains("Subtotal  50.00 USD"), "{text}");
    assert!(
        html.contains("alert(1)&lt;&#x2f;script&gt;&lt;&#x2f;b&gt;,<br>it is 66.00 USD.</p>"),
        "{html}"
    );
    assert!(html.contains("<p>Track: 1Z999AA10123456784</p>"), "{html}");
    assert!(html.contains("Demo &amp; Co") && html.contains("Subtotal"));
}

#[test]
fn mistakes_in_own_words_are_errors() {
    for bad in [
        "{{ order.nope }}",
        "{{ nope }}",
        "{{ order.number",
        "{% include 'layout.html' %}",
        "{% for a in range(100000) %}{% endfor %}",
    ] {
        assert!(own(bad, "x").is_err(), "{bad}");
        assert!(own("x", bad).is_err(), "{bad}");
    }
}

/// The wording staff start from says what the built-in email says.
#[test]
fn default_wording_matches_the_built_in_emails() {
    let sample = sample_order("AUD");
    for (name, topic) in EMAILS {
        assert_eq!(template_for(topic), Some(name));
        let w = default_wording(name).expect("wording");
        for status in ["fulfilled", "partially_fulfilled"] {
            let mut o = sample.clone();
            o["fulfillment_status"] = status.into();
            let built_in = render(topic, "S", &o).expect("r").expect("mail");
            let from_words = render_with(topic, "S", &o, Some(&w))
                .expect("r")
                .expect("mail");
            assert_eq!(built_in.subject, from_words.subject);
            let words = |t: &str| {
                let mut l: Vec<_> = t.lines().map(str::trim).map(str::to_owned).collect();
                l.retain(|x| !x.is_empty());
                l.sort();
                l
            };
            assert_eq!(words(&built_in.text), words(&from_words.text), "{name}");
            assert!(built_in.text.contains("66.00 AUD"));
        }
    }
    assert_eq!(default_wording("nope"), None);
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
