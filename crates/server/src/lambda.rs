//! AWS Lambda entry point: the same router as `serve` behind an API Gateway HTTP API, plus one worker pass
//! when the function is invoked with `WORKER_PASS` (EventBridge schedule, or an async invoke).
//!
//! The two cannot be confused: API Gateway wraps every request, so a caller only controls fields inside
//! the event, never the whole event.

use std::future::Future;

use axum::Router;
use lambda_http::lambda_runtime::{Error, LambdaEvent};
use lambda_http::request::LambdaRequest;
use lambda_http::{Adapter, Service};
use serde_json::{Value, json};

/// `{"task":"worker"}`: the invocation payload that asks for a worker pass.
fn is_worker_pass(event: &Value) -> bool {
    *event == json!({"task": "worker"})
}

/// Lambda runs the bundle's `bootstrap` binary without arguments: default to `lambda` there. `on_lambda` =
/// `AWS_LAMBDA_RUNTIME_API` is set.
pub fn args(mut args: Vec<std::ffi::OsString>, on_lambda: bool) -> Vec<std::ffi::OsString> {
    if on_lambda && args.len() == 1 {
        args.push("lambda".into());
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

    #[test]
    fn lambda_is_the_default_command_only_on_lambda() {
        let os = |v: &[&str]| v.iter().map(Into::into).collect::<Vec<_>>();
        assert_eq!(args(os(&["bootstrap"]), true), os(&["bootstrap", "lambda"]));
        assert_eq!(args(os(&["bootstrap"]), false), os(&["bootstrap"]));
        assert_eq!(args(os(&["x", "migrate"]), true), os(&["x", "migrate"]));
    }
}
