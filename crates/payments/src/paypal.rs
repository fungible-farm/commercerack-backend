//! PayPal REST client (Orders v2, Payments v2, webhook verification) and PayPal → ledger mapping.
//!
//! 🤓 No crate: `paypal-rs` (last release 2024-06) has no captures/refunds or webhook verification and pins
//! reqwest 0.12. Only the few fields the ledger needs are typed here.
//! <https://developer.paypal.com/docs/api/orders/v2/>

use std::time::{Duration, Instant};

use commercerack_core::Error;
use secrecy::ExposeSecret;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json, value::RawValue};
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::Config;
use crate::status::{IntentStatus, Transition, Txn, TxnKind, TxnStatus};

/// Renew the access token this long before PayPal expires it.
const TOKEN_MARGIN: Duration = Duration::from_mins(1);

/// PayPal currencies with cents. <https://developer.paypal.com/api/rest/reference/currency-codes/>
const TWO_DECIMALS: [&str; 21] = [
    "AUD", "BRL", "CAD", "CHF", "CNY", "CZK", "DKK", "EUR", "GBP", "HKD", "ILS", "MXN", "MYR",
    "NOK", "NZD", "PHP", "PLN", "SEK", "SGD", "THB", "USD",
];

/// ISO minor units → PayPal's decimal string (`1999 USD` → `"19.99"`, `500 JPY` → `"500"`).
///
/// # Errors
/// `Invalid` when PayPal does not take the currency.
pub fn to_value(minor: i64, code: &str) -> Result<String, Error> {
    if code == "JPY" {
        return Ok(minor.to_string());
    }
    if !TWO_DECIMALS.contains(&code) {
        return Err(Error::invalid(format!(
            "currency {code} not supported by PayPal checkout"
        )));
    }
    Ok(format!("{}.{:02}", minor / 100, minor % 100))
}

/// PayPal's decimal string → ISO minor units; `None` when it is not an exact, non-negative amount.
#[must_use]
pub fn to_minor(value: &str, code: &str) -> Option<i64> {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let (whole, frac) = value.split_once('.').unwrap_or((value, "00"));
    if !digits(whole) || !digits(frac) || frac.len() > 2 {
        return None;
    }
    let whole: i64 = whole.parse().ok()?;
    let frac: i64 = format!("{frac:0<2}").parse().ok()?;
    if code == "JPY" {
        return (frac == 0).then_some(whole);
    }
    whole.checked_mul(100)?.checked_add(frac)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Amount {
    pub currency_code: String,
    pub value: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Link {
    pub href: String,
    pub rel: String,
}

/// Last path segment of the link `rel` whose path contains `/{kind}/` (e.g. `up` → `/v2/payments/captures/ID`).
fn linked<'a>(links: &'a [Link], rel: &str, kind: &str) -> Option<&'a str> {
    let marker = format!("/{kind}/");
    links
        .iter()
        .filter(|l| l.rel == rel)
        .find_map(|l| l.href.split_once(&marker))
        .map(|(_, id)| id)
        .filter(|id| is_id(id))
}

/// PayPal object ids are short alphanumerics; anything else must not reach a request path.
#[must_use]
pub fn is_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

#[derive(Debug, Clone, Default, Deserialize)]
struct RelatedIds {
    order_id: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Supplementary {
    #[serde(default)]
    related_ids: RelatedIds,
}

#[derive(Debug, Clone, Deserialize)]
struct StatusDetails {
    reason: Option<String>,
}

/// `/v2/payments/captures/{id}`, also embedded in a captured order and in `PAYMENT.CAPTURE.*` events.
#[derive(Debug, Clone, Deserialize)]
pub struct Capture {
    pub id: String,
    pub status: String,
    pub amount: Amount,
    /// `<shop id>:<order id>`, set when the PayPal order was created.
    pub custom_id: Option<String>,
    #[serde(default)]
    supplementary_data: Supplementary,
    status_details: Option<StatusDetails>,
    #[serde(default)]
    links: Vec<Link>,
}

impl Capture {
    /// The PayPal order this capture belongs to.
    #[must_use]
    pub fn order_id(&self) -> Option<&str> {
        self.supplementary_data
            .related_ids
            .order_id
            .as_deref()
            .or_else(|| linked(&self.links, "up", "orders"))
    }
}

/// `/v2/payments/refunds/{id}`: the resource of `PAYMENT.CAPTURE.REFUNDED` and `.REVERSED`.
#[derive(Debug, Clone, Deserialize)]
pub struct Refund {
    pub id: String,
    pub status: Option<String>,
    pub amount: Amount,
    #[serde(default)]
    links: Vec<Link>,
}

impl Refund {
    #[must_use]
    pub fn capture_id(&self) -> Option<&str> {
        linked(&self.links, "up", "captures")
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
struct UnitPayments {
    #[serde(default)]
    captures: Vec<Capture>,
}

#[derive(Debug, Clone, Deserialize)]
struct Unit {
    custom_id: Option<String>,
    #[serde(default)]
    payments: UnitPayments,
}

/// `/v2/checkout/orders/{id}`. Ours always have one purchase unit.
#[derive(Debug, Clone, Deserialize)]
pub struct Order {
    pub id: String,
    pub status: String,
    #[serde(default)]
    purchase_units: Vec<Unit>,
}

impl Order {
    /// The newest capture, carrying the purchase unit's `custom_id` when it has none itself.
    #[must_use]
    pub fn capture(&self) -> Option<Capture> {
        let u = self.purchase_units.first()?;
        let mut c = u.payments.captures.last()?.clone();
        c.custom_id = c.custom_id.or_else(|| u.custom_id.clone());
        Some(c)
    }
}

/// `custom_id` of a purchase unit: how a webhook finds its tenant (like Stripe's `metadata.shop_id`).
#[must_use]
pub fn custom_id(shop: Uuid, order: Uuid) -> String {
    format!("{shop}:{order}")
}

fn shop_of(custom_id: Option<&str>) -> Option<Uuid> {
    custom_id?.split_once(':')?.0.parse().ok()
}

fn minor(a: &Amount) -> Result<i64, Error> {
    to_minor(&a.value, &a.currency_code)
        .ok_or_else(|| Error::Internal(format!("paypal amount {} {}", a.value, a.currency_code)))
}

/// A capture (from an order, a webhook or a lookup) as a ledger change on PayPal order `order_id`.
///
/// # Errors
/// An amount that is not an exact number of minor units.
pub fn from_capture(order_id: &str, c: &Capture) -> Result<Option<Transition>, Error> {
    let (status, txn) = match c.status.as_str() {
        // refunded captures were captured first: their refunds arrive as rows of their own
        "COMPLETED" | "PARTIALLY_REFUNDED" | "REFUNDED" => {
            (IntentStatus::Succeeded, TxnStatus::Success)
        }
        "PENDING" => (IntentStatus::Processing, TxnStatus::Pending),
        "DECLINED" | "FAILED" => (IntentStatus::RequiresPaymentMethod, TxnStatus::Failure),
        _ => return Ok(None),
    };
    Ok(Some(Transition {
        stripe_intent_id: order_id.to_owned(),
        shop_id: shop_of(c.custom_id.as_deref()),
        status: Some(status),
        txn: Some(Txn {
            kind: TxnKind::Sale,
            status: txn,
            amount_minor: minor(&c.amount)?,
            currency: c.amount.currency_code.clone(),
            stripe_object_id: c.id.clone(),
            failure_code: (txn == TxnStatus::Failure)
                .then(|| c.status_details.as_ref()?.reason.clone())
                .flatten(),
        }),
    }))
}

/// Money given back on capture `c`: a refund, or (`reversed`) funds PayPal pulled back, which counts like a
/// lost dispute. One ledger row per PayPal refund id, so each row's amount is final, not a running total.
///
/// # Errors
/// An amount that is not an exact number of minor units.
pub fn from_refund(c: &Capture, r: &Refund, reversed: bool) -> Result<Option<Transition>, Error> {
    let Some(order_id) = c.order_id() else {
        return Ok(None);
    };
    let (kind, done) = if reversed {
        (TxnKind::Dispute, TxnStatus::Failure) // funds gone
    } else {
        (TxnKind::Refund, TxnStatus::Success)
    };
    let status = match r.status.as_deref() {
        Some("PENDING") => TxnStatus::Pending,
        Some("FAILED" | "CANCELLED") => return Ok(None), // no money moved
        _ => done,
    };
    Ok(Some(Transition {
        stripe_intent_id: order_id.to_owned(),
        shop_id: shop_of(c.custom_id.as_deref()),
        status: None,
        txn: Some(Txn {
            kind,
            status,
            amount_minor: minor(&r.amount)?,
            currency: r.amount.currency_code.clone(),
            stripe_object_id: r.id.clone(),
            failure_code: None,
        }),
    }))
}

/// A failed PayPal call.
#[derive(Debug)]
pub enum ApiError {
    /// PayPal answered with an error; `issue` is the machine code (`INSTRUMENT_DECLINED`, …).
    Status { status: u16, issue: String },
    /// No usable answer (network, timeout, unexpected body). The call may have taken effect.
    Transport(String),
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Status { status, issue } => write!(f, "paypal {status} {issue}"),
            Self::Transport(m) => write!(f, "paypal: {m}"),
        }
    }
}

impl From<ApiError> for Error {
    fn from(e: ApiError) -> Self {
        Self::Internal(e.to_string())
    }
}

/// `details[0].issue`, else the error's `name`.
fn issue(body: &Value) -> String {
    body.pointer("/details/0/issue")
        .or_else(|| body.get("name"))
        .or_else(|| body.get("error")) // OAuth errors
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_owned()
}

/// What a new PayPal order charges.
pub struct NewOrder<'a> {
    pub shop_id: Uuid,
    pub shop_name: &'a str,
    pub order_id: Uuid,
    pub amount: Amount,
}

/// The `PAYPAL-*` headers of one webhook delivery.
pub struct Signature<'a> {
    pub transmission_id: &'a str,
    pub transmission_time: &'a str,
    pub transmission_sig: &'a str,
    pub cert_url: &'a str,
    pub auth_algo: &'a str,
}

pub struct Client {
    http: reqwest::Client,
    base: String,
    id: String,
    secret: secrecy::SecretString,
    token: Mutex<Option<(String, Instant)>>,
}

impl Client {
    /// # Errors
    /// The HTTP client cannot be built.
    pub fn new(cfg: &Config) -> Result<Self, Error> {
        // reqwest is built with `rustls-no-provider`: pin ring like commercerack-auth does.
        // Err = a provider is already installed, which is fine.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let http = reqwest::Client::builder()
            .timeout(crate::HTTP_TIMEOUT)
            .build()
            .map_err(|e| Error::Internal(format!("paypal http client: {e}")))?;
        Ok(Self {
            http,
            base: cfg.paypal_base().to_owned(),
            id: cfg.paypal_client_id.clone(),
            secret: cfg.paypal_client_secret.clone(),
            token: Mutex::new(None),
        })
    }

    async fn token(&self) -> Result<String, ApiError> {
        #[derive(Deserialize)]
        struct Token {
            access_token: String,
            expires_in: u64,
        }
        let mut cached = self.token.lock().await; // held across the call: one login at a time
        if let Some((t, until)) = &*cached
            && !until.saturating_duration_since(Instant::now()).is_zero()
        {
            return Ok(t.clone());
        }
        let req = self
            .http
            .post(format!("{}/v1/oauth2/token", self.base))
            .basic_auth(&self.id, Some(self.secret.expose_secret()))
            .header("content-type", "application/x-www-form-urlencoded")
            .body("grant_type=client_credentials");
        let t: Token = read(req).await?;
        let ttl = Duration::from_secs(t.expires_in).saturating_sub(TOKEN_MARGIN);
        *cached = Some((t.access_token.clone(), Instant::now() + ttl));
        Ok(t.access_token)
    }

    async fn call<T: serde::de::DeserializeOwned>(
        &self,
        req: reqwest::RequestBuilder,
    ) -> Result<T, ApiError> {
        let res = read(req.bearer_auth(self.token().await?)).await;
        if matches!(res, Err(ApiError::Status { status: 401, .. })) {
            *self.token.lock().await = None; // revoked early: log in again on the next call
        }
        res
    }

    /// `POST /v2/checkout/orders` (intent CAPTURE); returns the order id for the JS SDK.
    ///
    /// # Errors
    /// PayPal refused or could not be reached.
    pub async fn create_order(&self, o: &NewOrder<'_>) -> Result<Order, ApiError> {
        let body = json!({
            "intent": "CAPTURE",
            "purchase_units": [{
                "reference_id": o.order_id,
                "custom_id": custom_id(o.shop_id, o.order_id),
                "amount": o.amount,
            }],
            "payment_source": { "paypal": { "experience_context": {
                "brand_name": o.shop_name,
                "user_action": "PAY_NOW",
                // the address was collected (and shipping quoted) by our checkout
                "shipping_preference": "NO_SHIPPING",
                // no eChecks: money now, or a decline now
                "payment_method_preference": "IMMEDIATE_PAYMENT_REQUIRED",
            }}},
        });
        self.call(
            self.http
                .post(format!("{}/v2/checkout/orders", self.base))
                // mandatory with `payment_source`; a fresh key, because each click starts a new PayPal order
                // (they expire after 3 h) and only one of them is ever captured
                .header("paypal-request-id", Uuid::new_v4().to_string())
                .json(&body),
        )
        .await
    }

    /// `POST /v2/checkout/orders/{id}/capture`. An order captured before is returned as it is.
    ///
    /// # Errors
    /// PayPal refused (`INSTRUMENT_DECLINED`, …) or could not be reached.
    pub async fn capture_order(&self, id: &str) -> Result<Order, ApiError> {
        let res = self
            .call(
                self.http
                    .post(format!("{}/v2/checkout/orders/{id}/capture", self.base))
                    .header("prefer", "return=representation")
                    .json(&json!({})),
            )
            .await;
        match res {
            Err(ApiError::Status { issue, .. }) if issue == "ORDER_ALREADY_CAPTURED" => {
                self.order(id).await
            }
            r => r,
        }
    }

    /// # Errors
    /// PayPal refused or could not be reached.
    pub async fn order(&self, id: &str) -> Result<Order, ApiError> {
        self.call(
            self.http
                .get(format!("{}/v2/checkout/orders/{id}", self.base)),
        )
        .await
    }

    /// # Errors
    /// PayPal refused or could not be reached.
    pub async fn capture(&self, id: &str) -> Result<Capture, ApiError> {
        self.call(
            self.http
                .get(format!("{}/v2/payments/captures/{id}", self.base)),
        )
        .await
    }

    /// Refund part or all of a capture; `key` makes a retry return the first refund.
    ///
    /// # Errors
    /// PayPal refused or could not be reached.
    pub async fn refund(
        &self,
        capture: &str,
        amount: &Amount,
        key: &str,
    ) -> Result<Refund, ApiError> {
        self.call(
            self.http
                .post(format!(
                    "{}/v2/payments/captures/{capture}/refund",
                    self.base
                ))
                .header("paypal-request-id", key)
                .header("prefer", "return=representation")
                .json(&json!({ "amount": amount })),
        )
        .await
    }

    /// Did PayPal send this webhook? `event` goes back byte for byte: a re-serialized body fails.
    ///
    /// # Errors
    /// PayPal refused or could not be reached.
    pub async fn verify(
        &self,
        webhook_id: &str,
        s: &Signature<'_>,
        event: &RawValue,
    ) -> Result<bool, ApiError> {
        #[derive(Serialize)]
        struct Req<'a> {
            transmission_id: &'a str,
            transmission_time: &'a str,
            transmission_sig: &'a str,
            cert_url: &'a str,
            auth_algo: &'a str,
            webhook_id: &'a str,
            webhook_event: &'a RawValue,
        }
        #[derive(Deserialize)]
        struct Res {
            verification_status: String,
        }
        let r: Res = self
            .call(
                self.http
                    .post(format!(
                        "{}/v1/notifications/verify-webhook-signature",
                        self.base
                    ))
                    .json(&Req {
                        transmission_id: s.transmission_id,
                        transmission_time: s.transmission_time,
                        transmission_sig: s.transmission_sig,
                        cert_url: s.cert_url,
                        auth_algo: s.auth_algo,
                        webhook_id,
                        webhook_event: event,
                    }),
            )
            .await?;
        Ok(r.verification_status == "SUCCESS")
    }
}

/// Send and decode; 🚩 errors carry PayPal's issue code only, never the request (credentials, token).
async fn read<T: serde::de::DeserializeOwned>(req: reqwest::RequestBuilder) -> Result<T, ApiError> {
    let transport = |e: reqwest::Error| ApiError::Transport(e.without_url().to_string());
    let res = req.send().await.map_err(transport)?;
    let status = res.status();
    if status.is_success() {
        return res.json().await.map_err(transport);
    }
    let body: Value = res.json().await.unwrap_or(Value::Null);
    Err(ApiError::Status {
        status: status.as_u16(),
        issue: issue(&body),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_round_trip_exactly() {
        for (minor, code, value) in [
            (1999, "USD", "19.99"),
            (2000, "AUD", "20.00"),
            (5, "EUR", "0.05"),
            (500, "JPY", "500"),
        ] {
            assert_eq!(to_value(minor, code).expect(code), value);
            assert_eq!(to_minor(value, code), Some(minor), "{value} {code}");
        }
        assert_eq!(to_minor("20", "AUD"), Some(2000));
        assert_eq!(to_minor("20.5", "AUD"), Some(2050));
        assert_eq!(to_minor("500.00", "JPY"), Some(500));
    }

    #[test]
    fn inexact_amounts_and_foreign_currencies_are_refused() {
        // KWD has 3 decimals, HUF/TWD none at PayPal (2 in ISO): never guess
        for c in ["KWD", "HUF", "TWD", "INR", "usd"] {
            assert!(to_value(1000, c).is_err(), "{c}");
        }
        for v in [
            "", ".", "1.", ".5", "1.999", "-1.00", "+1.00", "1,00", "1e3",
        ] {
            assert_eq!(to_minor(v, "USD"), None, "{v}");
        }
        assert_eq!(to_minor("1.50", "JPY"), None);
        assert_eq!(to_minor("99999999999999999999", "USD"), None);
        assert_eq!(to_minor("99999999999999999", "USD"), None, "overflow");
    }

    #[test]
    fn ids_never_carry_a_path() {
        assert!(is_id("5O190127TN364715T") && is_id("WH-1"));
        for bad in ["", "../x", "a/b", "a?b", "a b", &"x".repeat(65)] {
            assert!(!is_id(bad), "{bad}");
        }
        assert!(is_id(&"x".repeat(64)));
    }

    fn cap(status: &str) -> Capture {
        serde_json::from_value(json!({
            "id": "CAP1", "status": status,
            "amount": { "currency_code": "AUD", "value": "20.00" },
            "custom_id": custom_id(Uuid::nil(), Uuid::nil()),
            "status_details": { "reason": "DECLINED_BY_RISK" },
            "links": [
                { "rel": "self", "href": "https://api.paypal.com/v2/payments/captures/CAP1" },
                { "rel": "up", "href": "https://api.paypal.com/v2/checkout/orders/ORD1" }
            ]
        }))
        .expect("capture")
    }

    #[test]
    fn captures_map_to_status_and_row() {
        use IntentStatus as I;
        use TxnStatus as S;
        for (status, intent, txn, code) in [
            ("COMPLETED", I::Succeeded, S::Success, None),
            ("PARTIALLY_REFUNDED", I::Succeeded, S::Success, None),
            ("REFUNDED", I::Succeeded, S::Success, None),
            ("PENDING", I::Processing, S::Pending, None),
            (
                "DECLINED",
                I::RequiresPaymentMethod,
                S::Failure,
                Some("DECLINED_BY_RISK"),
            ),
            (
                "FAILED",
                I::RequiresPaymentMethod,
                S::Failure,
                Some("DECLINED_BY_RISK"),
            ),
        ] {
            let t = from_capture("ORD1", &cap(status))
                .expect("ok")
                .expect(status);
            assert_eq!(t.stripe_intent_id, "ORD1");
            assert_eq!(t.shop_id, Some(Uuid::nil()));
            assert_eq!(t.status, Some(intent), "{status}");
            let x = t.txn.expect("row");
            assert_eq!(
                (x.kind, x.status, x.amount_minor),
                (TxnKind::Sale, txn, 2000)
            );
            assert_eq!(x.failure_code.as_deref(), code, "{status}");
            assert_eq!(
                (x.stripe_object_id.as_str(), x.currency.as_str()),
                ("CAP1", "AUD")
            );
        }
        assert!(from_capture("ORD1", &cap("NEW_ONE")).expect("ok").is_none());
        let mut c = cap("COMPLETED");
        c.amount.value = "x".into();
        assert!(from_capture("ORD1", &c).is_err());
    }

    #[test]
    fn order_id_prefers_related_ids_then_the_up_link() {
        let mut c = cap("COMPLETED");
        assert_eq!(c.order_id(), Some("ORD1"));
        c.supplementary_data.related_ids.order_id = Some("ORD2".into());
        assert_eq!(c.order_id(), Some("ORD2"));
        c.supplementary_data.related_ids.order_id = None;
        c.links.clear();
        assert_eq!(c.order_id(), None);
    }

    #[test]
    fn refunds_and_reversals_map_to_their_own_rows() {
        let refund = |status: Value| -> Refund {
            serde_json::from_value(json!({
                "id": "REF1", "status": status,
                "amount": { "currency_code": "AUD", "value": "5.00" },
                "links": [{ "rel": "up", "href": "https://x/v2/payments/captures/CAP1" }]
            }))
            .expect("refund")
        };
        let row = |s: Value, reversed| {
            from_refund(&cap("REFUNDED"), &refund(s), reversed)
                .expect("ok")
                .map(|t| {
                    assert_eq!((t.stripe_intent_id.as_str(), t.status), ("ORD1", None));
                    let x = t.txn.expect("row");
                    assert_eq!((x.stripe_object_id.as_str(), x.amount_minor), ("REF1", 500));
                    (x.kind, x.status)
                })
        };
        assert_eq!(refund(Value::Null).capture_id(), Some("CAP1"));
        assert_eq!(
            row(json!("COMPLETED"), false),
            Some((TxnKind::Refund, TxnStatus::Success))
        );
        assert_eq!(
            row(Value::Null, false),
            Some((TxnKind::Refund, TxnStatus::Success))
        );
        assert_eq!(
            row(json!("PENDING"), false),
            Some((TxnKind::Refund, TxnStatus::Pending))
        );
        assert_eq!(row(json!("FAILED"), false), None);
        assert_eq!(row(json!("CANCELLED"), false), None);
        assert_eq!(
            row(json!("COMPLETED"), true),
            Some((TxnKind::Dispute, TxnStatus::Failure))
        );
    }

    #[test]
    fn issue_codes() {
        for (body, want) in [
            (
                json!({ "name": "UNPROCESSABLE_ENTITY", "details": [{ "issue": "INSTRUMENT_DECLINED" }] }),
                "INSTRUMENT_DECLINED",
            ),
            (
                json!({ "name": "RESOURCE_NOT_FOUND" }),
                "RESOURCE_NOT_FOUND",
            ),
            (json!({ "error": "invalid_client" }), "invalid_client"),
            (Value::Null, "unknown"),
        ] {
            assert_eq!(issue(&body), want);
        }
        let e = ApiError::Status {
            status: 422,
            issue: "INSTRUMENT_DECLINED".into(),
        };
        assert_eq!(e.to_string(), "paypal 422 INSTRUMENT_DECLINED");
        let e = ApiError::Transport("timed out".into());
        assert_eq!(e.to_string(), "paypal: timed out");
    }
}
