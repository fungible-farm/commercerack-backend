//! Topic → email (subject, text, html). Templates live in `templates/` and are embedded at build time.

use commercerack_events::Topic;
use minijinja::{Environment, Value as J, context};
use serde_json::Value;

use crate::format::format_money;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Email {
    pub to: String,
    pub subject: String,
    pub text: String,
    pub html: String,
}

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("template: {0}")]
    Template(#[from] minijinja::Error),
    #[error("payload has no recipient email")]
    NoRecipient,
}

const TEMPLATES: &[(&str, &str)] = &[
    ("layout.html", include_str!("../templates/layout.html")),
    ("lines.txt", include_str!("../templates/lines.txt")),
    (
        "order_confirmation.subject.txt",
        include_str!("../templates/order_confirmation.subject.txt"),
    ),
    (
        "order_confirmation.txt",
        include_str!("../templates/order_confirmation.txt"),
    ),
    (
        "order_confirmation.html",
        include_str!("../templates/order_confirmation.html"),
    ),
    (
        "payment_received.subject.txt",
        include_str!("../templates/payment_received.subject.txt"),
    ),
    (
        "payment_received.txt",
        include_str!("../templates/payment_received.txt"),
    ),
    (
        "payment_received.html",
        include_str!("../templates/payment_received.html"),
    ),
    (
        "shipped.subject.txt",
        include_str!("../templates/shipped.subject.txt"),
    ),
    ("shipped.txt", include_str!("../templates/shipped.txt")),
    ("shipped.html", include_str!("../templates/shipped.html")),
];

/// Template name for a topic; `None` = no customer email.
#[must_use]
pub fn template_for(topic: Topic) -> Option<&'static str> {
    match topic {
        Topic::OrderCreated => Some("order_confirmation"),
        Topic::OrderPaid => Some("payment_received"),
        Topic::OrderFulfilled => Some("shipped"),
        Topic::OrderCancelled | Topic::PaymentAnomaly => None,
    }
}

/// `{amount_minor, currency}` → `12.34 USD`; anything else renders empty.
fn money(v: &J) -> String {
    let amount = v
        .get_attr("amount_minor")
        .ok()
        .and_then(|a| i64::try_from(a).ok());
    let cur = v.get_attr("currency").ok().map(|c| c.to_string());
    match (amount, cur) {
        (Some(a), Some(c)) => format_money(a, &c),
        _ => String::new(),
    }
}

fn env() -> Result<Environment<'static>, minijinja::Error> {
    let mut env = Environment::new();
    for (name, src) in TEMPLATES {
        env.add_template(name, src)?;
    }
    env.add_filter("money", money);
    Ok(env)
}

/// Tracking number from the latest `fulfilled` timeline entry of an Order payload.
fn tracking(order: &Value) -> Option<String> {
    order["events"]
        .as_array()?
        .iter()
        .rev()
        .find(|e| e["kind"] == "fulfilled")?["data"]["tracking"]
        .as_str()
        .map(str::to_owned)
}

/// Render the customer email for an outbox event whose payload is an `Order`. `Ok(None)`: topic sends nothing.
pub fn render(topic: Topic, shop_name: &str, order: &Value) -> Result<Option<Email>, RenderError> {
    let Some(name) = template_for(topic) else {
        return Ok(None);
    };
    let to = order["email"]
        .as_str()
        .filter(|e| !e.trim().is_empty())
        .ok_or(RenderError::NoRecipient)?
        .to_owned();
    let env = env()?;
    let ctx = context! {
        shop => context! { name => shop_name },
        order => J::from(minijinja::value::Serde(order)),
        tracking => tracking(order),
    };
    let subject = env
        .get_template(&format!("{name}.subject.txt"))?
        .render(&ctx)?
        .trim()
        .replace(['\r', '\n'], " ");
    let text = env.get_template(&format!("{name}.txt"))?.render(&ctx)?;
    let html = env.get_template(&format!("{name}.html"))?.render(&ctx)?;
    Ok(Some(Email {
        to,
        subject,
        text,
        html,
    }))
}
