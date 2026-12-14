//! In-process rate limits (governor GCRA, keyed): login / registration per client IP and per account,
//! discount + gift card code attempts per client IP. Exceeded → 429 `rate_limited`.
//! Per process: several API replicas each allow the quota (put a shared limiter in front for more).

use std::net::{IpAddr, SocketAddr};
use std::num::NonZeroU32;

use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::request::Parts;
use commercerack_core::Error;
use commercerack_core::config::Config;
use governor::{DefaultKeyedRateLimiter, Quota, RateLimiter};

use crate::AppState;

/// Forget idle keys once a limiter tracks this many.
const RETAIN_ABOVE: usize = 10_000;

type Keyed = DefaultKeyedRateLimiter<String>;

pub struct Limits {
    login_ip: Option<Keyed>,
    login_account: Option<Keyed>,
    codes_ip: Option<Keyed>,
}

fn keyed(per_min: u32) -> Option<Keyed> {
    NonZeroU32::new(per_min).map(|n| RateLimiter::keyed(Quota::per_minute(n)))
}

fn check(l: Option<&Keyed>, key: &str) -> Result<(), Error> {
    let Some(l) = l else { return Ok(()) };
    if l.len() > RETAIN_ABOVE {
        l.retain_recent();
    }
    l.check_key(&key.to_owned()).map_err(|_| Error::RateLimited)
}

impl Limits {
    #[must_use]
    pub fn new(cfg: &Config) -> Self {
        Self {
            login_ip: keyed(cfg.rate_login_ip_per_min),
            login_account: keyed(cfg.rate_login_account_per_min),
            codes_ip: keyed(cfg.rate_codes_per_min),
        }
    }

    /// Staff/customer login and registration: one attempt from `ip` for the account `email` in `scope`
    /// (`"<kind>:<shop>"`). The email is keyed exactly as login matches it (`normalize_email`).
    pub fn login(&self, ip: &ClientIp, scope: &str, email: &str) -> Result<(), Error> {
        check(self.login_ip.as_ref(), &ip.0)?;
        check(self.login_account.as_ref(), &account_key(scope, email))
    }

    /// One discount / gift card code attempt from `ip`.
    pub fn code(&self, ip: &ClientIp) -> Result<(), Error> {
        check(self.codes_ip.as_ref(), &ip.0)
    }
}

fn account_key(scope: &str, email: &str) -> String {
    format!("{scope}:{}", commercerack_core::normalize_email(email))
}

/// Client IP for rate limiting. `CRK_TRUSTED_PROXY_HOPS = N > 0`: the N-th `X-Forwarded-For` entry
/// from the right, i.e. the address the outermost of N trusted proxies appended (entries left of it are
/// client-controlled). With `0`, too few entries or an entry that is not an IP: the TCP peer
/// (`ConnectInfo`), else `"unknown"` (in-process callers, tests).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientIp(pub String);

impl FromRequestParts<AppState> for ClientIp {
    type Rejection = Error;

    fn from_request_parts(
        parts: &mut Parts,
        st: &AppState,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> + Send {
        std::future::ready(Ok(client_ip(parts, st.cfg.trusted_proxy_hops)))
    }
}

fn forwarded(parts: &Parts, hops: usize) -> Option<IpAddr> {
    if hops == 0 {
        return None;
    }
    let entries: Vec<&str> = parts
        .headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .collect();
    let i = entries.len().checked_sub(hops)?;
    entries[i].trim().parse().ok()
}

fn client_ip(parts: &Parts, hops: usize) -> ClientIp {
    forwarded(parts, hops)
        .or_else(|| {
            parts
                .extensions
                .get::<ConnectInfo<SocketAddr>>()
                .map(|c| c.0.ip())
        })
        .map_or_else(
            || ClientIp("unknown".to_owned()),
            |ip| ClientIp(ip.to_string()),
        )
}

#[cfg(test)]
mod tests {
    use super::{ClientIp, Limits, client_ip};
    use axum::extract::ConnectInfo;
    use axum::http::Request;
    use commercerack_core::Error;
    use commercerack_core::config::Config;

    fn parts(xff: Option<&str>, peer: Option<&str>) -> axum::http::request::Parts {
        let mut b = Request::builder();
        if let Some(x) = xff {
            b = b.header("x-forwarded-for", x);
        }
        let mut p = b.body(()).expect("req").into_parts().0;
        if let Some(a) = peer {
            p.extensions.insert(ConnectInfo::<std::net::SocketAddr>(
                a.parse().expect("addr"),
            ));
        }
        p
    }

    /// Review round 2 F2: with N trusted proxy hops the client is the address the outermost trusted
    /// proxy appended (N-th entry from the right); whatever the client put in front is ignored.
    #[test]
    fn client_ip_is_nth_forwarded_entry_from_the_right() {
        let ip = |s: &str| ClientIp(s.to_owned());
        let peer = Some("9.9.9.9:443");
        // client-supplied spoof first, then what nginx ($proxy_add_x_forwarded_for) appended
        let p = parts(Some(" 6.6.6.6 , 1.2.3.4"), peer);
        assert_eq!(client_ip(&p, 0), ip("9.9.9.9"), "0 hops: socket peer");
        assert_eq!(client_ip(&p, 1), ip("1.2.3.4"));
        assert_eq!(client_ip(&p, 2), ip("6.6.6.6"));
        // nginx `X-Forwarded-For $remote_addr` (overwrite): one entry
        assert_eq!(client_ip(&parts(Some("1.2.3.4"), peer), 1), ip("1.2.3.4"));
        // fewer entries than hops, empty or garbage entry: the socket peer
        assert_eq!(client_ip(&parts(Some("1.2.3.4"), peer), 2), ip("9.9.9.9"));
        assert_eq!(client_ip(&parts(Some(""), peer), 1), ip("9.9.9.9"));
        assert_eq!(client_ip(&parts(None, peer), 1), ip("9.9.9.9"));
        assert_eq!(
            client_ip(&parts(Some("1.2.3.4, evil"), peer), 1),
            ip("9.9.9.9")
        );
        assert_eq!(client_ip(&parts(None, None), 1), ip("unknown"));
    }

    #[test]
    fn client_ip_counts_entries_across_repeated_headers() {
        let mut p = parts(Some("6.6.6.6"), Some("9.9.9.9:1"));
        p.headers
            .append("x-forwarded-for", "5.5.5.5, 1.2.3.4".parse().expect("hv"));
        assert_eq!(client_ip(&p, 1), ClientIp("1.2.3.4".into()));
        assert_eq!(client_ip(&p, 3), ClientIp("6.6.6.6".into()));
    }

    #[test]
    fn quotas_per_key_and_zero_disables() {
        let l = Limits::new(&Config {
            rate_login_ip_per_min: 3,
            rate_login_account_per_min: 2,
            rate_codes_per_min: 0,
            ..Config::default()
        });
        let ip = ClientIp("1.1.1.1".into());
        assert!(l.login(&ip, "staff:s", "A@x").is_ok());
        assert!(l.login(&ip, "staff:s", " a@x ").is_ok());
        assert!(
            matches!(l.login(&ip, "staff:s", "\ta@X"), Err(Error::RateLimited)),
            "account key is trimmed + case-folded like login"
        );
        assert!(
            matches!(l.login(&ip, "staff:s", "b@x"), Err(Error::RateLimited)),
            "ip budget spent"
        );
        assert!(
            l.login(&ClientIp("2.2.2.2".into()), "staff:s", "b@x")
                .is_ok()
        );
        for _ in 0..100 {
            assert!(l.code(&ip).is_ok(), "0 = unlimited");
        }
    }
}
