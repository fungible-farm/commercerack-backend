//! `serve`: the HTTP listener with the limits that `axum::serve` does not offer.

use std::future::Future;
use std::net::{SocketAddr, TcpListener};
use std::time::Duration;

use axum::Router;
use hyper_util::rt::TokioTimer;

/// Longest wait for the headers of a request, also between two requests on one connection.
pub const HEADERS: Duration = Duration::from_secs(20);
/// Open requests get this long to finish after a shutdown signal; Kubernetes and Docker kill after 30 s / 10 s.
const DRAIN: Duration = Duration::from_secs(9);

/// Serve until `shutdown`. `ConnectInfo` carries the client address (rate limits).
///
/// # Errors
/// The listener cannot be used.
pub async fn serve(
    listener: TcpListener,
    router: Router,
    headers: Duration,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    listener.set_nonblocking(true)?;
    let handle = axum_server::Handle::new();
    let stop = handle.clone();
    tokio::spawn(async move {
        shutdown.await;
        stop.graceful_shutdown(Some(DRAIN));
    });
    let mut server = axum_server::from_tcp(listener)?.handle(handle);
    server
        .http_builder()
        .http1()
        .timer(TokioTimer::new())
        .header_read_timeout(headers);
    server
        .serve(router.into_make_service_with_connect_info::<SocketAddr>())
        .await
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::Router;
    use axum::routing::get;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    /// A client that never finishes its headers is cut off; a proper request is answered, and shutdown ends it.
    #[tokio::test]
    async fn half_a_request_does_not_keep_the_connection() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = l.local_addr().expect("addr");
        let app = Router::new().route("/", get(|| async { "ok" }));
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(super::serve(l, app, Duration::from_millis(200), async {
            let _ = stopped.await;
        }));
        let wait = Duration::from_secs(10);

        let mut slow = TcpStream::connect(addr).await.expect("connect");
        slow.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n")
            .await
            .expect("half");
        let mut rest = Vec::new();
        let end = tokio::time::timeout(wait, slow.read_to_end(&mut rest)).await;
        assert!(end.is_ok(), "closed by the server");
        assert!(!rest.starts_with(b"HTTP/1.1 200"));

        let mut good = TcpStream::connect(addr).await.expect("connect");
        good.write_all(b"GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
            .await
            .expect("send");
        let mut all = Vec::new();
        good.read_to_end(&mut all).await.expect("answer");
        assert!(all.starts_with(b"HTTP/1.1 200"));

        stop.send(()).expect("running");
        let done = tokio::time::timeout(wait, server).await.expect("stops");
        done.expect("task").expect("serve");
    }
}
