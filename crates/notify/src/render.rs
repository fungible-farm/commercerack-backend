//! Topic → email (subject, text, html). Templates live in `templates/` and are embedded at build time.

use commercerack_events::Topic;
use minijinja::{Environment, UndefinedBehavior, Value as J, context};
use serde_json::Value;

use crate::format::format_money;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Email {
    pub to: String,
    /// Where answers go; the sender address when `None`.
    pub reply_to: Option<String>,
    pub subject: String,
    pub text: String,
    pub html: String,
}

/// A shop's own words for one email. Both are minijinja templates in plain text; the lines and totals of
/// the order are added below the message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wording {
    pub subject: String,
    pub message: String,
}

/// Emails a shop can reword.
pub const EMAILS: [(&str, Topic); 3] = [
    ("order_confirmation", Topic::EmailConfirmation),
    ("payment_received", Topic::OrderPaid),
    ("shipped", Topic::OrderFulfilled),
];

/// Instructions a shop's own template may use: enough for any email, little for a runaway loop.
const FUEL: u64 = 50_000;

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("template: {0}")]
    Template(#[from] minijinja::Error),
    #[error("order has no recipient email")]
    NoRecipient,
}

const TEMPLATES: &[(&str, &str)] = &[
    ("own.txt", include_str!("../templates/own.txt")),
    ("own.html", include_str!("../templates/own.html")),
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
        Topic::EmailConfirmation => Some("order_confirmation"),
        Topic::OrderPaid => Some("payment_received"),
        Topic::OrderFulfilled | Topic::ResendShipped => Some("shipped"),
        // created: anyone can place an order with somebody else's address, so it alone sends nothing
        Topic::OrderCreated | Topic::OrderCancelled | Topic::PaymentAnomaly => None,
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

/// Tracking number from the latest `fulfilled` timeline entry of an order.
fn tracking(order: &Value) -> Option<String> {
    order["events"]
        .as_array()?
        .iter()
        .rev()
        .find(|e| e["kind"] == "fulfilled")?["data"]["tracking"]
        .as_str()
        .map(str::to_owned)
}

/// The built-in wording of `name`, to start editing from; `None` = no such email.
#[must_use]
pub fn default_wording(name: &str) -> Option<Wording> {
    let (subject, message) = match name {
        "order_confirmation" => (
            include_str!("../templates/order_confirmation.subject.txt"),
            include_str!("../templates/order_confirmation.message.txt"),
        ),
        "payment_received" => (
            include_str!("../templates/payment_received.subject.txt"),
            include_str!("../templates/payment_received.message.txt"),
        ),
        "shipped" => (
            include_str!("../templates/shipped.subject.txt"),
            include_str!("../templates/shipped.message.txt"),
        ),
        _ => return None,
    };
    Some(Wording {
        subject: subject.trim_end().to_owned(),
        message: message.trim_end().to_owned(),
    })
}

/// An invented order in `currency`, for previews.
#[must_use]
pub fn sample_order(currency: &str) -> Value {
    let json = include_str!("../templates/sample_order.json").replace("USD", currency);
    serde_json::from_str(&json).unwrap_or_default()
}

/// Fill in one of the shop's own templates. A variable that does not exist is an error, not a gap.
fn own(source: &str, ctx: &J) -> Result<String, minijinja::Error> {
    let mut env = Environment::new();
    env.set_undefined_behavior(UndefinedBehavior::SemiStrict);
    env.set_fuel(Some(FUEL));
    env.add_filter("money", money);
    env.render_str(source, ctx)
}

/// Render the customer email for an outbox event about `order` (a serialised `Order`). `Ok(None)`: topic sends nothing.
pub fn render(topic: Topic, shop_name: &str, order: &Value) -> Result<Option<Email>, RenderError> {
    render_with(topic, shop_name, order, None)
}

/// [`render`] with the shop's own words, if it has any.
pub fn render_with(
    topic: Topic,
    shop_name: &str,
    order: &Value,
    wording: Option<&Wording>,
) -> Result<Option<Email>, RenderError> {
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
    let (subject, text, html) = if let Some(w) = wording {
        let message = own(&w.message, &ctx)?.trim().replace("\r\n", "\n");
        let paragraphs: Vec<Vec<String>> = message
            .split("\n\n")
            .map(|p| p.trim().lines().map(str::to_owned).collect::<Vec<_>>())
            .filter(|p| !p.is_empty())
            .collect();
        let ctx = context! { message => &message, paragraphs => paragraphs, ..ctx.clone() };
        (
            own(&w.subject, &ctx)?,
            env.get_template("own.txt")?.render(&ctx)?,
            env.get_template("own.html")?.render(&ctx)?,
        )
    } else {
        (
            env.get_template(&format!("{name}.subject.txt"))?
                .render(&ctx)?,
            env.get_template(&format!("{name}.txt"))?.render(&ctx)?,
            env.get_template(&format!("{name}.html"))?.render(&ctx)?,
        )
    };
    let subject = subject.trim().replace(['\r', '\n'], " ");
    Ok(Some(Email {
        to,
        reply_to: None,
        subject,
        text,
        html,
    }))
}
