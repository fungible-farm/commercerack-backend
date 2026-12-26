//! Sends an [`Email`] through the Amazon SES v2 API. lettre only builds the MIME message.
//!
//! Every shop is an SES tenant: its own domain, reputation and suppression list. SES refuses a message whose
//! sender or configuration set does not belong to the tenant, so one shop cannot send as another.

use aws_sdk_sesv2::Client;
use aws_sdk_sesv2::error::DisplayErrorContext;
use aws_sdk_sesv2::primitives::Blob;
use aws_sdk_sesv2::types::{EmailContent, MessageTag, RawMessage};
use commercerack_events::Topic;
use lettre::Message;
use lettre::message::header::{HeaderName, HeaderValue};
use lettre::message::{Mailbox, MultiPart};
use uuid::Uuid;

use crate::render::Email;

#[derive(Debug, thiserror::Error)]
pub enum MailerError {
    #[error("address: {0}")]
    Address(#[from] lettre::address::AddressError),
    #[error("message: {0}")]
    Message(#[from] lettre::error::Error),
    #[error("ses: {0}")]
    Ses(String),
}

/// Who sends, and why.
#[derive(Debug, Clone, Copy)]
pub struct Sender<'a> {
    pub shop_id: Uuid,
    pub shop_name: &'a str,
    /// Address on a domain of the shop's tenant (`shops.mail_from`).
    pub from: &'a str,
    pub event_id: Uuid,
    pub topic: Topic,
}

/// SES tenant of a shop, and the name of its configuration set. Terraform creates both under this name.
#[must_use]
pub fn tenant(shop_id: Uuid) -> String {
    format!("crk-{shop_id}")
}

#[derive(Clone)]
pub struct Mailer {
    ses: Client,
}

impl Mailer {
    #[must_use]
    pub fn new(ses: Client) -> Self {
        Self { ses }
    }

    /// Send, tagged with the event so that SES' own events can be traced back to it. Returns the SES message
    /// id.
    ///
    /// # Errors
    /// Bad address, or SES refused the message (callers retry).
    pub async fn send(&self, e: &Email, s: &Sender<'_>) -> Result<String, MailerError> {
        let raw = RawMessage::builder()
            .data(Blob::new(message(e, s)?.formatted()))
            .build()
            .map_err(|e| MailerError::Ses(e.to_string()))?;
        let tenant = tenant(s.shop_id);
        let mut req = self
            .ses
            .send_email()
            .tenant_name(&tenant)
            .configuration_set_name(&tenant)
            .content(EmailContent::builder().raw(raw).build());
        for (name, value) in [
            ("event_id", s.event_id.to_string()),
            ("topic", s.topic.as_str().replace('.', "_")), // tags allow no dot
        ] {
            let tag = MessageTag::builder().name(name).value(value).build();
            req = req.email_tags(tag.map_err(|e| MailerError::Ses(e.to_string()))?);
        }
        let out = req
            .send()
            .await
            .map_err(|e| MailerError::Ses(DisplayErrorContext(e).to_string()))?;
        Ok(out.message_id.unwrap_or_default())
    }
}

fn message(e: &Email, s: &Sender<'_>) -> Result<Message, MailerError> {
    let from = Mailbox::new(Some(s.shop_name.to_owned()), s.from.parse()?);
    let mut m = Message::builder().from(from).to(e.to.parse()?);
    if let Some(r) = &e.reply_to {
        m = m.reply_to(r.parse()?);
    }
    // RFC 3834 and its Exchange counterpart: autoresponders and mail agents must not answer this mail
    for (name, value) in [
        ("Auto-Submitted", "auto-generated"),
        ("X-Auto-Response-Suppress", "All"),
    ] {
        let name = HeaderName::new_from_ascii_str(name);
        m = m.raw_header(HeaderValue::new(name, value.to_owned()));
    }
    Ok(m.subject(&e.subject)
        .multipart(MultiPart::alternative_plain_html(
            e.text.clone(),
            e.html.clone(),
        ))?)
}
