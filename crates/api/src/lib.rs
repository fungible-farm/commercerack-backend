//! commercerack-api: axum REST.
//!
//! | prefix | auth | tenant |
//! |---|---|---|
//! | `/admin/api/v1` | `Authorization: Bearer` staff session or API key | from the token |
//! | `/storefront/api/v1` | optional customer bearer | `X-Shop-Domain` header, else `Host` |
//!
//! With `CRK_SERVE_DOCS`, `GET /openapi.json` serves the generated spec and `GET /docs` serves Scalar.

pub mod admin;
pub mod admin_customers;
pub mod admin_media;
pub mod admin_promo;
pub mod admin_reports;
pub mod admin_settings;
pub mod admin_shipping;
pub mod admin_transfer;
pub mod bootstrap;
pub mod extract;
pub mod limit;
pub mod storefront;
pub mod zitadel_hook;

use std::sync::Arc;

use axum::Router;
use axum::extract::FromRef;
use axum::http::{HeaderName, HeaderValue, header};
use axum::middleware::from_fn_with_state;
use axum::routing::get;
use commercerack_core::config::Config;
use sqlx::PgPool;
use tower_http::set_header::SetResponseHeaderLayer;
use utoipa::OpenApi;
use utoipa_axum::router::OpenApiRouter;
use utoipa_scalar::{Scalar, Servable};

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub cfg: Arc<Config>,
    pub media: commercerack_media::Store,
    pub limits: Arc<limit::Limits>,
    /// Customer SSO token verifier (Zitadel); `None` → OIDC login off.
    pub oidc: Arc<commercerack_auth::oidc::Registry>,
    /// Staff SSO (Microsoft Entra ID); `None` → Entra login off.
    pub entra: Option<Arc<commercerack_auth::entra::Entra>>,
    /// Refunds and captures; [`app_with`] adds the payment providers.
    pub desk: commercerack_payments::desk::Desk,
    /// How the payment providers are set up; [`app_with`] fills it in.
    pub payments: Vec<commercerack_payments::config::ProviderStatus>,
}

impl AppState {
    /// Builds the media store from `cfg.media_store`.
    ///
    /// # Errors
    /// Bad media store URL or unusable directory.
    pub fn new(pool: PgPool, cfg: Config) -> Result<Self, commercerack_media::store::StoreError> {
        let media = commercerack_media::Store::from_url(&cfg.media_store)?;
        Ok(Self {
            desk: commercerack_payments::desk::Desk::new(pool.clone(), None, None),
            payments: commercerack_payments::Config::default().status(),
            pool,
            limits: Arc::new(limit::Limits::new(&cfg)),
            cfg: Arc::new(cfg),
            media,
            oidc: Arc::new(commercerack_auth::oidc::Registry::new(None, "")),
            entra: None,
        })
    }

    /// Enable Entra staff login (`POST /admin/api/v1/auth/entra`).
    #[must_use]
    pub fn with_entra(mut self, e: Option<commercerack_auth::entra::Entra>) -> Self {
        self.entra = e.map(Arc::new);
        self
    }

    /// Enable OIDC customer login (`POST /storefront/api/v1/auth/oidc`).
    #[must_use]
    pub fn with_oidc(mut self, v: Option<commercerack_auth::oidc::Verifier>) -> Self {
        self.oidc = Arc::new(commercerack_auth::oidc::Registry::new(
            v,
            &self.cfg.oidc_issuers,
        ));
        self
    }
}

/// Storefront extractors accept the IdP access token directly; first sight links it like `/auth/oidc`.
struct CustomerLinker;

impl commercerack_auth::IdentityLinker for CustomerLinker {
    fn link<'a>(
        &'a self,
        pool: &'a PgPool,
        shop_id: uuid::Uuid,
        id: &'a commercerack_auth::oidc::Identity,
    ) -> std::pin::Pin<
        Box<dyn Future<Output = Result<uuid::Uuid, commercerack_core::Error>> + Send + 'a>,
    > {
        Box::pin(async move {
            let mut t = commercerack_db::tenant_tx(pool, shop_id)
                .await
                .map_err(commercerack_db::map_err)?;
            let c = commercerack_customer::sign_in_oidc(&mut t, shop_id, id, None).await?;
            extract::commit(t).await?;
            Ok(c)
        })
    }
}

impl FromRef<AppState> for Option<commercerack_auth::OidcBearer> {
    fn from_ref(s: &AppState) -> Self {
        Some(commercerack_auth::OidcBearer {
            registry: s.oidc.clone(),
            linker: Arc::new(CustomerLinker),
        })
    }
}

impl FromRef<AppState> for PgPool {
    fn from_ref(s: &AppState) -> PgPool {
        s.pool.clone()
    }
}

#[derive(OpenApi)]
#[openapi(
    info(title = "CommerceRack API", description = "Headless commerce: admin + storefront REST. Money is integer minor units + ISO 4217 currency."),
    tags((name = "admin", description = "Shop administration (staff / API key)"), (name = "storefront", description = "Public storefront API")),
    modifiers(&BearerAuth)
)]
struct ApiDoc;

struct BearerAuth;

impl utoipa::Modify for BearerAuth {
    fn modify(&self, api: &mut utoipa::openapi::OpenApi) {
        use utoipa::openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme};
        api.components
            .get_or_insert_with(Default::default)
            .add_security_scheme(
                "bearer",
                SecurityScheme::Http(HttpBuilder::new().scheme(HttpAuthScheme::Bearer).build()),
            );
    }
}

/// Router + OpenAPI document (before state is applied), with or without `/admin/api/v1`.
fn api(admin: bool) -> (Router<AppState>, utoipa::openapi::OpenApi) {
    let mut router = OpenApiRouter::with_openapi(ApiDoc::openapi());
    if admin {
        router = router.nest(
            "/admin/api/v1",
            admin::routes()
                .merge(admin_shipping::routes())
                .merge(admin_media::routes())
                .merge(admin_promo::routes())
                .merge(admin_settings::routes())
                .merge(admin_customers::routes())
                .merge(admin_reports::routes())
                .merge(admin_transfer::routes()),
        );
    }
    let (router, spec) = router
        .nest("/storefront/api/v1", storefront::routes())
        .split_for_parts();
    // payments routes carry their own state; the spec is static so `openapi` needs no Stripe keys
    (
        router,
        spec.nest(
            PAYMENTS_PREFIX,
            commercerack_payments::PaymentsApi::openapi(),
        ),
    )
}

const PAYMENTS_PREFIX: &str = "/storefront/api/v1/payments";

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    api(true).1
}

pub fn app(state: AppState) -> Router {
    app_with(state, None)
}

/// `app` plus payments (`PAYMENTS_PREFIX` + `/webhooks/{stripe,paypal}`) when `payments` is set.
pub fn app_with(
    mut state: AppState,
    payments: Option<commercerack_payments::PaymentsState>,
) -> Router {
    let (mut router, spec) = api(state.cfg.serve_admin);
    if let Some(p) = payments {
        state.desk = p.desk();
        state.payments = p.status();
        let p = p.with_oidc(Option::<commercerack_auth::OidcBearer>::from_ref(&state));
        let (pay, _) = commercerack_payments::storefront_routes(p.clone()).split_for_parts();
        let hooks = commercerack_payments::webhook_routes(p);
        router = router
            .nest(
                PAYMENTS_PREFIX,
                pay.layer(from_fn_with_state(state.clone(), limit::payments)),
            )
            .merge(hooks.layer(from_fn_with_state(state.clone(), limit::webhooks)));
    }
    if state.media.local {
        router = router.route("/media/{*key}", get(admin_media::serve));
    }
    let cors = cors(&state.cfg.cors_origins);
    if state.cfg.serve_docs {
        let json = spec.clone();
        router = router
            .route(
                "/openapi.json",
                get(move || async move { axum::Json(json) }),
            )
            .merge(
                Router::from(Scalar::with_url("/docs", spec))
                    .layer(security_header(header::CONTENT_SECURITY_POLICY, DOCS_CSP)),
            );
    }
    router
        .route("/healthz", get(|| async { "ok" }))
        .route(
            "/webhooks/zitadel",
            axum::routing::post(zitadel_hook::zitadel),
        )
        .layer(axum::middleware::map_response(vary_on_shop))
        .layer(cors)
        .layer(tower::util::option_layer(timeout(
            state.cfg.request_timeout_secs,
        )))
        // outermost, so errors of the layers above have them too; a route's own value stays
        .layer(security_header(header::CONTENT_SECURITY_POLICY, API_CSP))
        .layer(security_header(header::X_CONTENT_TYPE_OPTIONS, "nosniff"))
        .layer(security_header(header::STRICT_TRANSPORT_SECURITY, HSTS))
        .layer(tower_http::trace::TraceLayer::new_for_http())
        .with_state(state)
}

/// Responses are data: a browser that opens one runs, loads and frames nothing.
const API_CSP: &str =
    "default-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
/// Scalar's page: an inline script plus its bundle from the CDN.
const DOCS_CSP: &str = "default-src 'none'; script-src 'unsafe-inline' https://cdn.jsdelivr.net; \
    style-src 'unsafe-inline' https://cdn.jsdelivr.net; font-src https: data:; img-src https: data:; \
    connect-src 'self'; base-uri 'none'; frame-ancestors 'none'";
/// A year. Browsers ignore it over plain http. No `includeSubDomains`: shops bring their own domains.
const HSTS: &str = "max-age=31536000";

fn security_header(name: HeaderName, value: &'static str) -> SetResponseHeaderLayer<HeaderValue> {
    SetResponseHeaderLayer::if_not_present(name, HeaderValue::from_static(value))
}

/// `CRK_REQUEST_TIMEOUT_SECS`, body upload included. A dropped handler rolls its transaction back; a payment
/// call that was under way is settled by its webhook or the payments sweep.
fn timeout(secs: u64) -> Option<tower_http::timeout::TimeoutLayer> {
    let after = std::time::Duration::from_secs(secs);
    (secs > 0).then(|| {
        tower_http::timeout::TimeoutLayer::with_status_code(
            axum::http::StatusCode::SERVICE_UNAVAILABLE,
            after,
        )
    })
}

/// The tenant comes from `X-Shop-Domain` (else `Host`), so caches must key on it (review issue 6).
/// Appended, so CORS's own `Vary` values stay.
async fn vary_on_shop(mut res: axum::response::Response) -> axum::response::Response {
    res.headers_mut()
        .append(header::VARY, HeaderValue::from_static("x-shop-domain"));
    res
}

fn cors(origins: &str) -> tower_http::cors::CorsLayer {
    use axum::http::Method;
    use tower_http::cors::{AllowOrigin, CorsLayer};
    let list: Vec<HeaderValue> = origins
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter_map(|o| o.parse().ok())
        .collect();
    CorsLayer::new()
        .allow_origin(AllowOrigin::list(list))
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PATCH,
            Method::PUT,
            Method::DELETE,
        ])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            HeaderName::from_static("x-shop-domain"),
        ])
}
