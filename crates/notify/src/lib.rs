//! commercerack-notify: transactional email for outbox events.
//!
//! | topic | template | to |
//! |---|---|---|
//! | `order.created` | `order_confirmation` | order email |
//! | `order.paid` | `payment_received` | order email |
//! | `order.fulfilled` | `shipped` (with tracking) | order email |
//! | `order.cancelled` | none | — |
//!
//! A shop can replace the subject and message of an email with its own (`Wording`).
//!
//! `render` is pure (templates embedded, HTML auto-escaped); `Mailer` sends via lettre
//! (`smtp://` / `smtps://` / `file://dir` / `stub:`).

pub mod format;
pub mod mailer;
pub mod render;

pub use format::format_money;
pub use mailer::{Mailer, MailerError};
pub use render::{Email, RenderError, Wording, render, render_with};
