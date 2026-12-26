//! AWS Lambda entry point: the same router as `serve` behind an API Gateway HTTP API, plus one worker pass
//! when the function is invoked with `WORKER_PASS` (EventBridge schedule, or an async invoke). A second function
//! runs the same bundle with `CRK_LAMBDA_COMMAND=mail` and answers the email queue (`run_mail`).
//!
//! The two cannot be confused: API Gateway wraps every request, so a caller only controls fields inside
//! the event, never the whole event.
//!
//! Every HTTP request must carry the edge proxy's secret (`x-crk-edge` = `CRK_EDGE_SECRET`): the API Gateway
//! address is public, and a direct caller could forge `X-Forwarded-For` (rate limits) and skip the edge.
//! `POST /internal/worker` runs a worker pass for the edge, right after a checkout or webhook.

use std::future::Future;

use aws_lambda_events::sqs::{BatchItemFailure, SqsBatchResponse, SqsEvent};
use axum::Router;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::IntoResponse;
use axum::routing::post;
use commercerack_jobs::Detail;
use lambda_http::lambda_runtime::{Error, LambdaEvent};
use lambda_http::request::LambdaRequest;
use lambda_http::{Adapter, Service};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Request header that carries the edge secret.
const EDGE_HEADER: &str = "x-crk-edge";

/// `router` plus `POST /internal/worker`, all behind the edge secret (403 without it).
///
/// # Errors
/// A secret under 32 characters: this address is public, so an unset or weak one must not start.
pub fn behind_edge<F>(
    router: Router,
    secret: &str,
    pass: impl Fn() -> F + Clone + Send + Sync + 'static,
) -> anyhow::Result<Router>
where
    F: Future<Output = anyhow::Result<()>> + Send,
{
    anyhow::ensure!(
        secret.len() >= 32,
        "CRK_EDGE_SECRET must be set to at least 32 characters"
    );
    let want = Sha256::digest(secret);
    let worker = move || async move {
        match pass().await {
            Ok(()) => StatusCode::NO_CONTENT,
            Err(e) => {
                tracing::error!(error = %format!("{e:#}"), "worker pass");
                StatusCode::INTERNAL_SERVER_ERROR
            }
        }
    };
    let guard = move |req: Request, next: Next| async move {
        // digests, not the values: comparing them leaks no useful timing
        let ok = req
            .headers()
            .get(EDGE_HEADER)
            .is_some_and(|v| Sha256::digest(v.as_bytes()) == want);
        if ok {
            next.run(req).await
        } else {
            StatusCode::FORBIDDEN.into_response()
        }
    };
    Ok(router
        .route("/internal/worker", post(worker))
        .layer(middleware::from_fn(guard)))
}

/// `{"task":"worker"}`: the invocation payload that asks for a worker pass.
fn is_worker_pass(event: &Value) -> bool {
    *event == json!({"task": "worker"})
}

/// Lambda runs the bundle's `bootstrap` binary without arguments: default to `command` there
/// (`CRK_LAMBDA_COMMAND`, else `lambda`). `on_lambda` = `AWS_LAMBDA_RUNTIME_API` is set.
pub fn args(
    mut args: Vec<std::ffi::OsString>,
    on_lambda: bool,
    command: &str,
) -> Vec<std::ffi::OsString> {
    if on_lambda && args.len() == 1 {
        args.push(command.into());
    }
    args
}

/// Answer one invocation. `pass` runs a worker pass; its error fails the invocation, so Lambda retries it
/// and the function's error metric shows it.
async fn handle<F>(
    router: Router,
    pass: impl FnOnce() -> F,
    event: LambdaEvent<Value>,
) -> Result<Value, Error>
where
    F: Future<Output = anyhow::Result<()>>,
{
    if is_worker_pass(&event.payload) {
        pass().await.map_err(|e| format!("{e:#}"))?;
        return Ok(json!({"ok": true}));
    }
    let request: LambdaRequest = serde_json::from_value(event.payload)?;
    let response = Adapter::from(router)
        .call(LambdaEvent::new(request, event.context))
        .await?;
    Ok(serde_json::to_value(response)?)
}

/// Serve invocations until Lambda stops the instance.
pub async fn run<F>(router: Router, pass: impl Fn() -> F) -> anyhow::Result<()>
where
    F: Future<Output = anyhow::Result<()>>,
{
    lambda_http::lambda_runtime::run(lambda_http::service_fn(|event| {
        handle(router.clone(), &pass, event)
    }))
    .await
    .map_err(|e| anyhow::anyhow!("lambda runtime: {e}"))
}

/// An EventBridge event as SQS carries it; `detail-type` and the rest are not needed.
#[derive(serde::Deserialize)]
struct Envelope {
    detail: Detail,
}

/// Handle each message on its own. The failed ones go back to the queue (`ReportBatchItemFailures`), and to
/// its dead-letter queue after a few tries.
async fn handle_mail<F>(event: SqsEvent, deliver: impl Fn(Detail) -> F) -> SqsBatchResponse
where
    F: Future<Output = anyhow::Result<()>>,
{
    let mut response = SqsBatchResponse::default();
    for m in event.records {
        let body = m.body.as_deref().unwrap_or_default();
        let result = match serde_json::from_str::<Envelope>(body) {
            Ok(e) => deliver(e.detail).await,
            Err(e) => Err(e.into()),
        };
        if let Err(e) = result {
            let id = m.message_id.unwrap_or_default();
            tracing::error!(message = id, error = %format!("{e:#}"), "email failed");
            let mut failure = BatchItemFailure::default();
            failure.item_identifier = id;
            response.batch_item_failures.push(failure);
        }
    }
    response
}

/// Serve the email queue until Lambda stops the instance.
pub async fn run_mail<F>(deliver: impl Fn(Detail) -> F) -> anyhow::Result<()>
where
    F: Future<Output = anyhow::Result<()>>,
{
    let deliver = &deliver;
    lambda_http::lambda_runtime::run(lambda_http::service_fn(
        |event: LambdaEvent<SqsEvent>| async move {
            Ok::<_, Error>(handle_mail(event.payload, deliver).await)
        },
    ))
    .await
    .map_err(|e| anyhow::anyhow!("lambda runtime: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Bytes;
    use axum::http::HeaderMap;
    use axum::routing::{get, post};
    use lambda_http::Context;

    fn http(method: &str, path: &str, body: Option<&str>, base64: bool) -> Value {
        json!({
            "version": "2.0",
            "routeKey": "$default",
            "rawPath": path,
            "rawQueryString": "a=1&b=x%20y",
            "headers": {
                "host": "api.example",
                "x-forwarded-for": "203.0.113.9, 198.51.100.7",
                "x-shop-domain": "lma0.example"
            },
            "requestContext": {
                "accountId": "123456789012",
                "apiId": "api",
                "domainName": "api.example",
                "http": {
                    "method": method, "path": path, "protocol": "HTTP/1.1",
                    "sourceIp": "198.51.100.7", "userAgent": "test"
                },
                "requestId": "r1",
                "routeKey": "$default",
                "stage": "$default",
                "timeEpoch": 0
            },
            "body": body,
            "isBase64Encoded": base64
        })
    }

    fn router() -> Router {
        Router::new()
            .route(
                "/show",
                get(|h: HeaderMap, uri: axum::http::Uri| async move {
                    format!(
                        "{} {} {}",
                        uri.query().unwrap_or_default(),
                        h["x-forwarded-for"].to_str().expect("ascii"),
                        h["x-shop-domain"].to_str().expect("ascii"),
                    )
                }),
            )
            .route(
                "/echo",
                post(|b: Bytes| async move { String::from_utf8(b.to_vec()).expect("utf8") }),
            )
    }

    async fn call(event: Value) -> Result<Value, Error> {
        let no_pass = || async { panic!("an HTTP event must not start a worker pass") };
        handle(
            router(),
            no_pass,
            LambdaEvent::new(event, Context::default()),
        )
        .await
    }

    #[tokio::test]
    async fn http_event_reaches_the_router() {
        let r = call(http("GET", "/show", None, false)).await.expect("ok");
        assert_eq!(r["statusCode"], 200);
        assert_eq!(
            r["body"], "a=1&b=x%20y 203.0.113.9, 198.51.100.7 lma0.example",
            "query, client IP chain and shop header arrive unchanged"
        );
        let r = call(http("GET", "/nope", None, false)).await.expect("ok");
        assert_eq!(r["statusCode"], 404);
    }

    /// Stripe signs the raw body: it must arrive byte for byte, base64-encoded by API Gateway or not.
    #[tokio::test]
    async fn body_arrives_byte_for_byte() {
        let raw = "{\"a\" :  \"é\"}\n";
        let r = call(http("POST", "/echo", Some(raw), false)).await;
        assert_eq!(r.expect("ok")["body"], raw);
        let r = call(http("POST", "/echo", Some("eyJhIiA6ICAiw6kifQo="), true)).await;
        assert_eq!(r.expect("ok")["body"], raw);
    }

    #[tokio::test]
    async fn worker_event_runs_a_pass_and_reports_failure() {
        let event = || LambdaEvent::new(json!({"task": "worker"}), Context::default());
        let r = handle(router(), || async { Ok(()) }, event()).await;
        assert_eq!(r.expect("ok"), json!({"ok": true}));
        let e = handle(router(), || async { anyhow::bail!("mail failed") }, event()).await;
        assert_eq!(e.expect_err("fails").to_string(), "mail failed");
    }

    /// The marker inside a request (body or query) is only data.
    #[tokio::test]
    async fn a_request_cannot_ask_for_a_pass() {
        let mut event = http("POST", "/echo", Some(r#"{"task":"worker"}"#), false);
        let r = call(event.clone()).await.expect("ok");
        assert_eq!(r["body"], r#"{"task":"worker"}"#);
        event["task"] = json!("worker");
        assert!(!is_worker_pass(&event));
    }

    #[tokio::test]
    async fn only_the_edge_gets_in() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static PASSES: AtomicUsize = AtomicUsize::new(0);
        let secret = "s".repeat(32);
        let pass = || async {
            PASSES.fetch_add(1, Ordering::SeqCst);
            Ok(())
        };
        let r = behind_edge(router(), &secret, pass).expect("router");
        let send = async |method: &str, path: &str, header: Option<&str>| {
            let mut event = http(method, path, None, false);
            if let Some(h) = header {
                event["headers"][EDGE_HEADER] = json!(h);
            }
            let no_pass = || async { panic!("HTTP event") };
            let r = handle(
                r.clone(),
                no_pass,
                LambdaEvent::new(event, Context::default()),
            );
            r.await.expect("ok")["statusCode"].clone()
        };
        for bad in [None, Some(""), Some("sss"), Some(&*"S".repeat(32))] {
            assert_eq!(send("GET", "/show", bad).await, 403, "{bad:?}");
            assert_eq!(
                send("GET", "/nope", bad).await,
                403,
                "{bad:?}: no route probing"
            );
            assert_eq!(send("POST", "/internal/worker", bad).await, 403, "{bad:?}");
        }
        assert_eq!(PASSES.load(Ordering::SeqCst), 0);
        assert_eq!(send("GET", "/show", Some(&secret)).await, 200);
        assert_eq!(send("POST", "/internal/worker", Some(&secret)).await, 204);
        assert_eq!(PASSES.load(Ordering::SeqCst), 1);

        let failing = behind_edge(router(), &secret, || async { anyhow::bail!("no db") });
        let mut event = http("POST", "/internal/worker", None, false);
        event["headers"][EDGE_HEADER] = json!(secret);
        let no_pass = || async { panic!("HTTP event") };
        let r = handle(
            failing.expect("router"),
            no_pass,
            LambdaEvent::new(event, Context::default()),
        );
        assert_eq!(r.await.expect("ok")["statusCode"], 500);
    }

    #[test]
    fn refuses_to_start_without_a_strong_edge_secret() {
        for weak in ["", "short", &"s".repeat(31)] {
            assert!(behind_edge(router(), weak, || async { Ok(()) }).is_err());
        }
    }

    #[test]
    fn lambda_is_the_default_command_only_on_lambda() {
        let os = |v: &[&str]| v.iter().map(Into::into).collect::<Vec<_>>();
        let args = |v: &[&str], on, command| args(os(v), on, command);
        let b = &["bootstrap"][..];
        assert_eq!(args(b, true, "lambda"), os(&["bootstrap", "lambda"]));
        assert_eq!(args(b, true, "mail"), os(&["bootstrap", "mail"]));
        assert_eq!(args(b, false, "lambda"), os(b));
        assert_eq!(
            args(&["x", "migrate"], true, "lambda"),
            os(&["x", "migrate"])
        );
    }

    /// One bad message does not hold up, or repeat, the others in its batch.
    #[tokio::test]
    async fn only_failed_messages_go_back_to_the_queue() {
        let detail = |topic: &str| {
            json!({
                "event_id": "019b5a00-0000-7000-8000-000000000001",
                "shop_id": "019b5a00-0000-7000-8000-000000000002",
                "order_id": "019b5a00-0000-7000-8000-000000000003",
                "topic": topic,
                "occurred_at": "2026-12-26T13:00:00Z"
            })
        };
        let message = |id: &str, body: String| json!({"messageId": id, "body": body});
        let event = |topic: &str| {
            json!({"version": "0", "source": "commercerack", "detail-type": topic, "detail": detail(topic)})
                .to_string()
        };
        let batch: SqsEvent = serde_json::from_value(json!({"Records": [
            message("ok", event("order.created")),
            message("ses-down", event("order.paid")),
            message("garbage", "{}".into()),
            message("ok-too", event("email.shipped")),
        ]}))
        .expect("batch");
        let seen = std::cell::RefCell::new(vec![]);
        let r = handle_mail(batch, |d| {
            seen.borrow_mut().push(d.topic.clone());
            async move {
                anyhow::ensure!(d.topic != "order.paid", "ses down");
                Ok(())
            }
        })
        .await;
        assert_eq!(
            seen.into_inner(),
            ["order.created", "order.paid", "email.shipped"]
        );
        assert_eq!(
            serde_json::to_value(r).expect("json"),
            json!({"batchItemFailures": [{"itemIdentifier": "ses-down"}, {"itemIdentifier": "garbage"}]})
        );
    }
}
