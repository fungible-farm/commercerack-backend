//! `/admin/api/v1` settings: staff, API keys, domains, email wording, payment setup.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use commercerack_auth::{Role, Staff, token};
use commercerack_core::Error;
use commercerack_db::{DbResultExt, Tx};
use commercerack_events::Topic;
use commercerack_notify::render::{self, EMAILS, Wording};
use commercerack_payments::config::ProviderStatus;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};
use uuid::Uuid;

use crate::AppState;
use crate::admin::shop_info;
use crate::extract::{Body, commit, staff_tx};

type R<T> = Result<Json<T>, Error>;

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_staff))
        .routes(routes!(end_staff_sessions))
        .routes(routes!(list_api_keys))
        .routes(routes!(revoke_api_key))
        .routes(routes!(list_domains, add_domain))
        .routes(routes!(delete_domain))
        .routes(routes!(list_email_templates))
        .routes(routes!(put_email_template, delete_email_template))
        .routes(routes!(preview_email_template))
        .routes(routes!(payment_status))
}

// ------------------------------------------------------------------ staff

/// Id, email, role, linked to Entra, has a password, last sign-in.
type StaffRow = (Uuid, String, String, bool, bool, Option<DateTime<Utc>>);

#[derive(Serialize, ToSchema)]
pub struct StaffMember {
    pub id: Uuid,
    /// Sign-in name.
    pub email: String,
    pub role: Role,
    /// Signs in with Microsoft Entra, which also decides the role.
    pub entra: bool,
    /// Can sign in with a password.
    pub password: bool,
    pub last_sign_in: Option<DateTime<Utc>>,
    /// Places this person is signed in now.
    pub sessions: i64,
}

/// Everyone who has access to the admin. Accounts and roles are managed in Microsoft Entra.
#[utoipa::path(get, path = "/staff", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = Vec<StaffMember>), (status = 403)))]
async fn list_staff(State(st): State<AppState>, s: Staff) -> R<Vec<StaffMember>> {
    s.require(Role::Admin)?;
    let mut t = staff_tx(&st, &s).await?;
    let rows: Vec<StaffRow> = sqlx::query_as(
        "SELECT u.id, u.email::text, u.role, \
           EXISTS (SELECT 1 FROM staff_identities i WHERE i.staff_user_id = u.id), \
           u.password_hash IS NOT NULL, \
           (SELECT max(a.created_at) FROM audit_log a \
            WHERE a.actor = 'staff:' || u.id::text AND a.action = 'sign_in') \
         FROM staff_users u ORDER BY u.email",
    )
    .fetch_all(&mut *t)
    .await
    .db()?;
    commit(t).await?;
    let sessions = token::staff_sessions(&st.pool, s.shop_id).await?;
    rows.into_iter()
        .map(|(id, email, role, entra, password, last_sign_in)| {
            Ok(StaffMember {
                id,
                email,
                role: Role::parse(&role).ok_or_else(|| Error::Internal("staff role".into()))?,
                entra,
                password,
                last_sign_in,
                sessions: sessions.iter().find(|x| x.0 == id).map_or(0, |x| x.1),
            })
        })
        .collect::<Result<_, _>>()
        .map(Json)
}

/// Sign a person out everywhere. They can sign in again unless their access was removed in Entra.
#[utoipa::path(delete, path = "/staff/{id}/sessions", tag = "admin", security(("bearer" = [])),
    responses((status = 204), (status = 403), (status = 404)))]
async fn end_staff_sessions(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, Error> {
    s.require(Role::Admin)?;
    let mut t = staff_tx(&st, &s).await?;
    let role: Option<String> = sqlx::query_scalar("SELECT role FROM staff_users WHERE id = $1")
        .bind(id)
        .fetch_optional(&mut *t)
        .await
        .db()?;
    let role = role.ok_or(Error::NotFound)?;
    if Role::parse(&role) > Some(s.role) {
        return Err(Error::Forbidden); // an admin cannot sign the owner out
    }
    commit(t).await?;
    token::revoke_staff_sessions(&st.pool, s.shop_id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------------ API keys

/// The shop's API keys, without their secrets.
#[utoipa::path(get, path = "/api-keys", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = Vec<token::ApiKey>), (status = 403)))]
async fn list_api_keys(State(st): State<AppState>, s: Staff) -> R<Vec<token::ApiKey>> {
    s.require(Role::Admin)?;
    token::list_api_keys(&st.pool, s.shop_id).await.map(Json)
}

/// Stop a key from working, from its next request on. This cannot be undone.
#[utoipa::path(delete, path = "/api-keys/{id}", tag = "admin", security(("bearer" = [])),
    responses((status = 204), (status = 403), (status = 404)))]
async fn revoke_api_key(
    State(st): State<AppState>,
    s: Staff,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, Error> {
    s.require(Role::Admin)?;
    if s.via_api_key {
        return Err(Error::Forbidden); // people manage keys, keys do not
    }
    commit(staff_tx(&st, &s).await?).await?; // recorded first, as in create_api_key
    token::revoke_api_key(&st.pool, s.shop_id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------------ domains

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct Domain {
    pub domain: String,
    /// The shop's first domain; it stays.
    pub is_primary: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Deserialize, ToSchema)]
pub struct NewDomain {
    /// Host name only, e.g. `shop.example.com`.
    pub domain: String,
}

async fn domains(t: &mut Tx) -> Result<Vec<Domain>, Error> {
    sqlx::query_as(
        "SELECT domain::text AS domain, is_primary, created_at FROM shop_domains \
         ORDER BY is_primary DESC, domain",
    )
    .fetch_all(&mut **t)
    .await
    .db()
}

/// `shop.example.com`: 2 or more labels of letters, digits and inner hyphens.
fn host_name(s: &str) -> Result<String, Error> {
    let d = s.trim().trim_end_matches('.').to_ascii_lowercase();
    let label = |l: &str| {
        (1..=63).contains(&l.len())
            && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && !l.starts_with('-')
            && !l.ends_with('-')
    };
    if d.len() <= 253 && d.contains('.') && d.split('.').all(label) {
        Ok(d)
    } else {
        Err(Error::invalid(
            "enter a host name such as shop.example.com, without https:// or a path",
        ))
    }
}

/// Addresses the shop answers on.
#[utoipa::path(get, path = "/domains", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = Vec<Domain>), (status = 403)))]
async fn list_domains(State(st): State<AppState>, s: Staff) -> R<Vec<Domain>> {
    s.require(Role::Admin)?;
    let mut t = staff_tx(&st, &s).await?;
    let d = domains(&mut t).await?;
    commit(t).await?;
    Ok(Json(d))
}

/// Answer on another domain (owner). Its DNS and certificate are set up where the store is hosted.
#[utoipa::path(post, path = "/domains", tag = "admin", security(("bearer" = [])), request_body = NewDomain,
    responses((status = 201, body = Vec<Domain>), (status = 403), (status = 409), (status = 422)))]
async fn add_domain(
    State(st): State<AppState>,
    s: Staff,
    Body(b): Body<NewDomain>,
) -> Result<(StatusCode, Json<Vec<Domain>>), Error> {
    s.require(Role::Owner)?;
    let domain = host_name(&b.domain)?;
    let mut t = staff_tx(&st, &s).await?;
    // DO NOTHING: the row may be another shop's, which RLS hides
    let added = sqlx::query(
        "INSERT INTO shop_domains (domain, shop_id) VALUES ($1::citext, $2) ON CONFLICT DO NOTHING",
    )
    .bind(&domain)
    .bind(s.shop_id)
    .execute(&mut *t)
    .await
    .db()?
    .rows_affected();
    if added == 0 {
        return Err(Error::conflict("this domain is already in use"));
    }
    let d = domains(&mut t).await?;
    commit(t).await?;
    Ok((StatusCode::CREATED, Json(d)))
}

/// Stop answering on a domain (owner). The primary domain stays.
#[utoipa::path(delete, path = "/domains/{domain}", tag = "admin", security(("bearer" = [])),
    responses((status = 204), (status = 403), (status = 404), (status = 409)))]
async fn delete_domain(
    State(st): State<AppState>,
    s: Staff,
    Path(domain): Path<String>,
) -> Result<StatusCode, Error> {
    s.require(Role::Owner)?;
    let mut t = staff_tx(&st, &s).await?;
    let primary: Option<bool> =
        sqlx::query_scalar("SELECT is_primary FROM shop_domains WHERE domain = $1::citext")
            .bind(&domain)
            .fetch_optional(&mut *t)
            .await
            .db()?;
    if primary.ok_or(Error::NotFound)? {
        return Err(Error::conflict("the primary domain cannot be removed"));
    }
    sqlx::query("DELETE FROM shop_domains WHERE domain = $1::citext")
        .bind(&domain)
        .execute(&mut *t)
        .await
        .db()?;
    commit(t).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------------ emails

#[derive(Serialize, ToSchema)]
pub struct EmailTemplate {
    /// `order_confirmation`, `payment_received` or `shipped`.
    pub name: String,
    pub subject: String,
    /// Plain text; the order's lines and totals are added below it.
    pub message: String,
    /// The shop's own wording; otherwise the built-in one.
    pub custom: bool,
}

#[derive(Deserialize, ToSchema)]
pub struct EmailWording {
    pub subject: String,
    pub message: String,
}

#[derive(Serialize, ToSchema)]
pub struct EmailPreview {
    pub subject: String,
    pub text: String,
    /// A full HTML document. Show it in a sandboxed frame.
    pub html: String,
}

fn topic(name: &str) -> Result<Topic, Error> {
    EMAILS
        .iter()
        .find(|e| e.0 == name)
        .map(|e| e.1)
        .ok_or(Error::NotFound)
}

fn built_in(name: &str) -> Result<EmailTemplate, Error> {
    let w = render::default_wording(name).ok_or(Error::NotFound)?;
    Ok(EmailTemplate {
        name: name.into(),
        subject: w.subject,
        message: w.message,
        custom: false,
    })
}

/// The email a customer would get, with an invented order.
async fn preview(
    st: &AppState,
    s: &Staff,
    name: &str,
    b: EmailWording,
) -> Result<(Wording, EmailPreview), Error> {
    let topic = topic(name)?;
    let w = Wording {
        subject: b.subject.trim().to_owned(),
        message: b.message.trim().to_owned(),
    };
    for (what, text, max) in [
        ("subject", &w.subject, 300),
        ("message", &w.message, 10_000),
    ] {
        if text.is_empty() || text.chars().count() > max {
            return Err(Error::invalid(format!(
                "the {what} needs 1 to {max} characters"
            )));
        }
    }
    let shop = shop_info(st, s.shop_id).await?;
    let order = render::sample_order(&shop.currency);
    let mail = render::render_with(topic, &shop.name, &order, Some(&w))
        .map_err(|e| Error::invalid(e.to_string()))?
        .ok_or(Error::NotFound)?;
    Ok((
        w,
        EmailPreview {
            subject: mail.subject,
            text: mail.text,
            html: mail.html,
        },
    ))
}

/// The emails customers get, in the wording in use.
#[utoipa::path(get, path = "/email-templates", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = Vec<EmailTemplate>), (status = 403)))]
async fn list_email_templates(State(st): State<AppState>, s: Staff) -> R<Vec<EmailTemplate>> {
    s.require(Role::Admin)?;
    let mut t = staff_tx(&st, &s).await?;
    let own: Vec<(String, String, String)> =
        sqlx::query_as("SELECT name, subject, message FROM email_templates")
            .fetch_all(&mut *t)
            .await
            .db()?;
    commit(t).await?;
    EMAILS
        .iter()
        .map(|(name, _)| match own.iter().find(|o| o.0 == *name) {
            Some((_, subject, message)) => Ok(EmailTemplate {
                name: (*name).into(),
                subject: subject.clone(),
                message: message.clone(),
                custom: true,
            }),
            None => built_in(name),
        })
        .collect::<Result<_, _>>()
        .map(Json)
}

/// Use the shop's own wording from the next email on. `{{ order.number }}` and the other variables of the
/// order are filled in; a mistake in them is refused here.
#[utoipa::path(put, path = "/email-templates/{name}", tag = "admin", security(("bearer" = [])), request_body = EmailWording,
    responses((status = 200, body = EmailTemplate), (status = 403), (status = 404), (status = 422)))]
async fn put_email_template(
    State(st): State<AppState>,
    s: Staff,
    Path(name): Path<String>,
    Body(b): Body<EmailWording>,
) -> R<EmailTemplate> {
    s.require(Role::Admin)?;
    let (w, _) = preview(&st, &s, &name, b).await?;
    let mut t = staff_tx(&st, &s).await?;
    sqlx::query(
        "INSERT INTO email_templates (shop_id, name, subject, message) VALUES ($1, $2, $3, $4) \
         ON CONFLICT (shop_id, name) DO UPDATE SET subject = excluded.subject, message = excluded.message",
    )
    .bind(s.shop_id)
    .bind(&name)
    .bind(&w.subject)
    .bind(&w.message)
    .execute(&mut *t)
    .await
    .db()?;
    commit(t).await?;
    Ok(Json(EmailTemplate {
        name,
        subject: w.subject,
        message: w.message,
        custom: true,
    }))
}

/// Back to the built-in wording.
#[utoipa::path(delete, path = "/email-templates/{name}", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = EmailTemplate), (status = 403), (status = 404)))]
async fn delete_email_template(
    State(st): State<AppState>,
    s: Staff,
    Path(name): Path<String>,
) -> R<EmailTemplate> {
    s.require(Role::Admin)?;
    let back = built_in(&name)?;
    let mut t = staff_tx(&st, &s).await?;
    sqlx::query("DELETE FROM email_templates WHERE name = $1")
        .bind(&name)
        .execute(&mut *t)
        .await
        .db()?;
    commit(t).await?;
    Ok(Json(back))
}

/// Show an email with this wording and an invented order. Nothing is saved or sent.
#[utoipa::path(post, path = "/email-templates/{name}/preview", tag = "admin", security(("bearer" = [])), request_body = EmailWording,
    responses((status = 200, body = EmailPreview), (status = 403), (status = 404), (status = 422)))]
async fn preview_email_template(
    State(st): State<AppState>,
    s: Staff,
    Path(name): Path<String>,
    Body(b): Body<EmailWording>,
) -> R<EmailPreview> {
    s.require(Role::Admin)?;
    preview(&st, &s, &name, b).await.map(|(_, p)| Json(p))
}

// ------------------------------------------------------------------ payments

/// How customers can pay. Keys are set on the server, never here.
#[utoipa::path(get, path = "/payment-providers", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = Vec<ProviderStatus>), (status = 403)))]
async fn payment_status(State(st): State<AppState>, s: Staff) -> R<Vec<ProviderStatus>> {
    s.require(Role::Admin)?;
    Ok(Json(st.payments))
}

#[cfg(test)]
mod tests {
    use super::host_name;

    #[test]
    fn host_names() {
        assert_eq!(
            host_name(" Shop.Example.com. ").expect("ok"),
            "shop.example.com"
        );
        let (l63, l64) = ("a".repeat(63), "a".repeat(64));
        assert!(host_name(&format!("{l63}.test")).is_ok());
        let long = |tail: usize| format!("{l63}.{l63}.{l63}.{}", "b".repeat(tail));
        assert!(host_name(&long(61)).is_ok(), "253");
        for bad in [
            "",
            "localhost",
            "https://a.test",
            "a.test/x",
            "a.test:80",
            "-a.test",
            "a-.test",
            "a..test",
            "a_b.test",
            "ä.test",
            &format!("{l64}.test"),
            &long(62),
        ] {
            assert!(host_name(bad).is_err(), "{bad}");
        }
    }
}
