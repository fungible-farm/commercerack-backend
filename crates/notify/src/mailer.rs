//! lettre transports behind one type. URL (`CRK_SMTP_URL`):
//! `smtp://host:1025` (plain, e.g. mailpit), `smtps://user:pass@host` / `smtp://…?tls=required`
//! (see lettre `from_url`), `file:///var/mail/crk` (one `.eml` per message), `stub:` (in-memory, tests).

use lettre::message::{Mailbox, MultiPart, header::MessageId};
use lettre::transport::stub::AsyncStubTransport;
use lettre::{AsyncFileTransport, AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};

use crate::render::Email;

#[derive(Debug, thiserror::Error)]
pub enum MailerError {
    #[error("mail config: {0}")]
    Config(String),
    #[error("address: {0}")]
    Address(#[from] lettre::address::AddressError),
    #[error("message: {0}")]
    Message(#[from] lettre::error::Error),
    #[error("smtp: {0}")]
    Smtp(#[from] lettre::transport::smtp::Error),
    #[error("file transport: {0}")]
    File(#[from] lettre::transport::file::Error),
    #[error("stub transport: {0}")]
    Stub(#[from] lettre::transport::stub::Error),
}

#[derive(Clone)]
enum Transport {
    Smtp(AsyncSmtpTransport<Tokio1Executor>),
    File(AsyncFileTransport<Tokio1Executor>),
    Stub(AsyncStubTransport),
}

#[derive(Clone)]
pub struct Mailer {
    transport: Transport,
    from: Mailbox,
}

impl Mailer {
    /// # Errors
    /// Unparseable URL or `from` address.
    pub fn from_url(url: &str, from: &str) -> Result<Self, MailerError> {
        let transport = if url == "stub:" {
            Transport::Stub(AsyncStubTransport::new_ok())
        } else if let Some(dir) = url.strip_prefix("file://") {
            Transport::File(AsyncFileTransport::new(dir))
        } else if url.starts_with("smtp://") || url.starts_with("smtps://") {
            Transport::Smtp(AsyncSmtpTransport::<Tokio1Executor>::from_url(url)?.build())
        } else {
            return Err(MailerError::Config(format!(
                "unsupported mail URL scheme (smtp://, smtps://, file://, stub:): {}",
                url.split(':').next().unwrap_or_default()
            )));
        };
        Ok(Self {
            transport,
            from: from.parse()?,
        })
    }

    /// In-memory transport; inspect with `sent()`.
    ///
    /// # Errors
    /// Bad `from` address.
    pub fn stub(from: &str) -> Result<Self, MailerError> {
        Self::from_url("stub:", from)
    }

    /// Messages accepted by the stub transport (raw RFC 5322); empty for other transports.
    pub async fn sent(&self) -> Vec<String> {
        match &self.transport {
            Transport::Stub(s) => s.messages().await.into_iter().map(|(_, m)| m).collect(),
            _ => Vec::new(),
        }
    }

    /// Build the multipart message. `message_id` makes retries recognisable (`<id@commercerack>`).
    ///
    /// # Errors
    /// Bad recipient address or header.
    pub fn build(
        &self,
        e: &Email,
        from_name: &str,
        message_id: &str,
    ) -> Result<Message, MailerError> {
        let from = Mailbox::new(Some(from_name.to_owned()), self.from.email.clone());
        let mut m = Message::builder().from(from).to(e.to.parse()?);
        if let Some(r) = &e.reply_to {
            m = m.reply_to(r.parse()?);
        }
        Ok(m.subject(&e.subject)
            .header(MessageId::from(format!("<{message_id}@commercerack>")))
            .multipart(MultiPart::alternative_plain_html(
                e.text.clone(),
                e.html.clone(),
            ))?)
    }

    /// # Errors
    /// Message build or transport failure (callers retry).
    pub async fn send(
        &self,
        e: &Email,
        from_name: &str,
        message_id: &str,
    ) -> Result<(), MailerError> {
        let m = self.build(e, from_name, message_id)?;
        match &self.transport {
            Transport::Smtp(t) => {
                t.send(m).await?;
            }
            Transport::File(t) => {
                t.send(m).await?;
            }
            Transport::Stub(t) => t.send(m).await?,
        }
        Ok(())
    }
}
