//! In-process rate limits (governor GCRA, keyed): login / registration per client IP, per (account,
//! client IP) and per account; discount + gift card code attempts, new carts, checkouts, payment calls and
//! PayPal webhooks per client IP. Exceeded → 429 `rate_limited`.
//! Per process: several API replicas each allow the quota (put a shared limiter in front for more).

use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::num::NonZeroU32;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, FromRequestParts, Request, State};
use axum::http::Method;
use axum::http::request::Parts;
use axum::middleware::Next;
use axum::response::Response;
use commercerack_core::Error;
use commercerack_core::config::Config;
use governor::{DefaultKeyedRateLimiter, Quota, RateLimiter};
use hashlink::LruCache;

use crate::AppState;

/// How often a limiter forgets idle keys (`retain_recent` + `shrink_to_fit`), amortised over checks.
const GC_EVERY: Duration = Duration::from_mins(1);
/// An (account, client) pair that logged in successfully skips the per-account cap for this long.
const KNOWN_TTL: Duration = Duration::from_hours(30 * 24);
/// Remembered staff (account, client) pairs per process (LRU beyond). Only staff logins fill it.
const KNOWN_STAFF_MAX: usize = 10_000;
/// Remembered customer (account, client) pairs per process (LRU beyond).
const KNOWN_CUSTOMERS_MAX: usize = 100_000;

/// Keyed GCRA limiter that periodically drops idle keys, so memory follows the active clients.
struct Limiter {
    rl: DefaultKeyedRateLimiter<String>,
    next_gc: Mutex<Instant>,
}

impl Limiter {
    fn per_minute(per_min: u32) -> Option<Self> {
        NonZeroU32::new(per_min).map(|n| Self::new(Quota::per_minute(n)))
    }

    fn new(q: Quota) -> Self {
        Self {
            rl: RateLimiter::keyed(q),
            next_gc: Mutex::new(Instant::now() + GC_EVERY),
        }
    }

    #[expect(
        clippy::needless_pass_by_value,
        reason = "callers build the key; governor borrows it as &String"
    )]
    fn check(&self, key: String) -> Result<(), Error> {
        self.maybe_gc(Instant::now());
        self.rl.check_key(&key).map_err(|_| Error::RateLimited)
    }

    /// At most once per `GC_EVERY`; a check never waits for another thread's gc.
    fn maybe_gc(&self, now: Instant) -> bool {
        let Ok(mut next) = self.next_gc.try_lock() else {
            return false;
        };
        if now < *next {
            return false;
        }
        *next = now + GC_EVERY;
        drop(next);
        self.rl.retain_recent();
        self.rl.shrink_to_fit();
        true
    }
}

fn check(l: Option<&Limiter>, key: String) -> Result<(), Error> {
    l.map_or(Ok(()), |l| l.check(key))
}

/// Bounded LRU of (account, client) pairs with a recent successful login: a full store evicts the
/// least recently used pair instead of refusing new ones (review round 3 R3-2).
struct KnownPairs(Mutex<LruCache<String, Instant>>);

impl KnownPairs {
    fn with_capacity(cap: usize) -> Self {
        Self(Mutex::new(LruCache::new(cap)))
    }

    fn contains(&self, key: &str, now: Instant) -> bool {
        let Ok(mut m) = self.0.lock() else {
            return false;
        };
        match m.get(key) {
            Some(until) if now < *until => true,
            Some(_) => {
                m.remove(key);
                false
            }
            None => false,
        }
    }

    fn insert(&self, key: String, now: Instant) {
        if let Ok(mut m) = self.0.lock() {
            m.insert(key, now + KNOWN_TTL);
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.0.lock().map_or(0, |m| m.len())
    }
}

/// Staff and customer pairs live in separate stores, so storefront traffic (anyone can register
/// customers) can neither evict staff pairs nor keep new ones out.
struct Known {
    staff: KnownPairs,
    customers: KnownPairs,
}

impl Default for Known {
    fn default() -> Self {
        Self {
            staff: KnownPairs::with_capacity(KNOWN_STAFF_MAX),
            customers: KnownPairs::with_capacity(KNOWN_CUSTOMERS_MAX),
        }
    }
}

impl Known {
    fn store(&self, scope: &str) -> &KnownPairs {
        if scope.starts_with("staff:") {
            &self.staff
        } else {
            &self.customers
        }
    }
}

/// Login: per client IP; per (account, client), the budget a single source has for one account; per
/// account across all clients (distributed guessing), which pairs with a recent successful login skip,
/// so a third party cannot lock the owner out of the addresses they use (review round 2 F4).
pub struct Limits {
    login_ip: Option<Limiter>,
    login_pair: Option<Limiter>,
    login_account: Option<Limiter>,
    codes_ip: Option<Limiter>,
    carts_ip: Option<Limiter>,
    checkout_ip: Option<Limiter>,
    payments_ip: Option<Limiter>,
    paypal_webhook_ip: Option<Limiter>,
    known: Known,
}

impl Limits {
    #[must_use]
    pub fn new(cfg: &Config) -> Self {
        Self {
            login_ip: Limiter::per_minute(cfg.rate_login_ip_per_min),
            login_pair: Limiter::per_minute(cfg.rate_login_account_per_min),
            login_account: Limiter::per_minute(cfg.rate_login_account_global_per_min),
            codes_ip: Limiter::per_minute(cfg.rate_codes_per_min),
            carts_ip: Limiter::per_minute(cfg.rate_carts_ip_per_min),
            checkout_ip: NonZeroU32::new(cfg.rate_checkout_ip_per_hour)
                .map(|n| Limiter::new(Quota::per_hour(n))),
            payments_ip: Limiter::per_minute(cfg.rate_payments_ip_per_min),
            paypal_webhook_ip: Limiter::per_minute(cfg.rate_paypal_webhook_ip_per_min),
            known: Known::default(),
        }
    }

    /// Staff/customer login and registration: one attempt from `ip` for the account `email` in `scope`
    /// (`"<kind>:<shop>"`). The email is keyed exactly as login matches it (`normalize_email`).
    pub fn login(&self, ip: &ClientIp, scope: &str, email: &str) -> Result<(), Error> {
        let account = account_key(scope, email);
        let pair = pair_key(&account, ip);
        check(self.login_ip.as_ref(), ip.0.clone())?;
        check(self.login_pair.as_ref(), pair.clone())?;
        if self.known.store(scope).contains(&pair, Instant::now()) {
            return Ok(());
        }
        check(self.login_account.as_ref(), account)
    }

    /// The login from `ip` succeeded: this pair skips the per-account cap from now on. Not for
    /// registrations: an unverified sign-up proves nothing about the address.
    pub fn login_succeeded(&self, ip: &ClientIp, scope: &str, email: &str) {
        self.known
            .store(scope)
            .insert(pair_key(&account_key(scope, email), ip), Instant::now());
    }

    /// SSO token exchange from `ip`: per-IP cap only. There is no password to guess (a forged token
    /// fails the signature check), and a per-account bucket keyed before verification would be shared
    /// by every SSO user.
    pub fn sso(&self, ip: &ClientIp) -> Result<(), Error> {
        check(self.login_ip.as_ref(), ip.0.clone())
    }

    /// One discount / gift card code attempt from `ip`.
    pub fn code(&self, ip: &ClientIp) -> Result<(), Error> {
        check(self.codes_ip.as_ref(), ip.0.clone())
    }

    /// One new cart from `ip`.
    pub fn cart(&self, ip: &ClientIp) -> Result<(), Error> {
        check(self.carts_ip.as_ref(), ip.0.clone())
    }

    /// One checkout from `ip`: until it is paid or expires, the order holds stock.
    pub fn checkout(&self, ip: &ClientIp) -> Result<(), Error> {
        check(self.checkout_ip.as_ref(), ip.0.clone())
    }
}

/// Around the payment routes: starting or capturing a payment calls the provider.
pub async fn payments(
    State(st): State<AppState>,
    ip: ClientIp,
    req: Request,
    next: Next,
) -> Result<Response, Error> {
    if req.method() == Method::POST {
        check(st.limits.payments_ip.as_ref(), ip.0)?;
    }
    Ok(next.run(req).await)
}

/// Around the provider webhooks: a PayPal delivery can only be verified by asking PayPal. Stripe's carry a
/// signature that is checked here, so they pass.
pub async fn webhooks(
    State(st): State<AppState>,
    ip: ClientIp,
    req: Request,
    next: Next,
) -> Result<Response, Error> {
    if req.uri().path() == "/webhooks/paypal" {
        check(st.limits.paypal_webhook_ip.as_ref(), ip.0)?;
    }
    Ok(next.run(req).await)
}

fn account_key(scope: &str, email: &str) -> String {
    format!("{scope}:{}", commercerack_core::normalize_email(email))
}

fn pair_key(account: &str, ip: &ClientIp) -> String {
    format!("{account}|{}", ip.0)
}

/// Client IP for rate limiting. `CRK_TRUSTED_PROXY_HOPS = N > 0`: the N-th `X-Forwarded-For` entry
/// from the right, i.e. the address the outermost of N trusted proxies appended (entries left of it are
/// client-controlled). With `0`, too few entries or an entry that is not an IP: the TCP peer
/// (`ConnectInfo`), else `"unknown"` (in-process callers, tests).
/// The key is the IPv4 address, or the IPv6 /64 (one subscriber's prefix; IPv4-mapped → IPv4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientIp(pub String);

impl From<IpAddr> for ClientIp {
    fn from(ip: IpAddr) -> Self {
        match ip {
            IpAddr::V4(v4) => Self(v4.to_string()),
            IpAddr::V6(v6) => {
                if let Some(v4) = v6.to_ipv4_mapped() {
                    return Self(v4.to_string());
                }
                let s = v6.segments();
                let net = Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0);
                Self(format!("{net}/64"))
            }
        }
    }
}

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
        .map_or_else(|| ClientIp("unknown".to_owned()), ClientIp::from)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{
        ClientIp, GC_EVERY, KNOWN_CUSTOMERS_MAX, KNOWN_TTL, KnownPairs, Limiter, Limits, client_ip,
    };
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

    /// Review round 2 F4: others guessing from other addresses cannot lock the owner out of an address
    /// they logged in from before; a brand-new address is still under the per-account cap.
    #[test]
    fn known_pair_skips_account_cap_and_pairs_are_per_client() {
        let l = Limits::new(&Config {
            rate_login_ip_per_min: 0,
            rate_login_account_per_min: 2,
            rate_login_account_global_per_min: 3,
            ..Config::default()
        });
        let ip = |s: &str| ClientIp(s.to_owned());
        let owner = ip("9.9.9.9");
        assert!(l.login(&owner, "staff:s", "a@x").is_ok());
        l.login_succeeded(&owner, "staff:s", "A@x ");
        assert!(l.login(&ip("1.0.0.1"), "staff:s", "a@x").is_ok());
        assert!(l.login(&ip("1.0.0.1"), "staff:s", "a@x").is_ok());
        assert!(
            matches!(
                l.login(&ip("1.0.0.1"), "staff:s", "a@x"),
                Err(Error::RateLimited)
            ),
            "per (account, client)"
        );
        assert!(
            matches!(
                l.login(&ip("1.0.0.2"), "staff:s", "a@x"),
                Err(Error::RateLimited)
            ),
            "account cap across clients spent"
        );
        assert!(l.login(&owner, "staff:s", "a@x").is_ok(), "known pair");
        assert!(
            matches!(l.login(&owner, "staff:s", "a@x"), Err(Error::RateLimited)),
            "known pair keeps its own (account, client) budget"
        );
        assert!(
            l.login(&ip("1.0.0.3"), "staff:s", "b@x").is_ok(),
            "other account"
        );
    }

    #[test]
    fn ipv6_is_keyed_by_64_and_mapped_ipv4_by_address() {
        let k = |s: &str| ClientIp::from(s.parse::<std::net::IpAddr>().expect("ip")).0;
        assert_eq!(k("2001:db8:1:2:aaaa::1"), "2001:db8:1:2::/64");
        assert_eq!(k("2001:db8:1:2:ffff:ffff:ffff:ffff"), "2001:db8:1:2::/64");
        assert_eq!(k("2001:db8:1:3::1"), "2001:db8:1:3::/64");
        assert_eq!(k("::ffff:1.2.3.4"), "1.2.3.4");
        assert_eq!(k("1.2.3.4"), "1.2.3.4");
        let p = parts(Some("2001:db8::7"), Some("[2001:db8:0:0:1::9]:443"));
        assert_eq!(client_ip(&p, 0).0, "2001:db8::/64");
        assert_eq!(client_ip(&p, 1).0, "2001:db8::/64");
    }

    /// Idle keys are dropped periodically (not only above a size), so memory follows active clients.
    #[test]
    fn limiter_forgets_idle_keys_once_per_interval() {
        let l =
            Limiter::new(governor::Quota::with_period(Duration::from_millis(1)).expect("quota"));
        for i in 0..50 {
            l.check(format!("k{i}")).expect("ok");
        }
        std::thread::sleep(Duration::from_millis(20));
        let start = Instant::now();
        assert!(!l.maybe_gc(start), "not due yet");
        assert_eq!(l.rl.len(), 50);
        let due = start + GC_EVERY;
        assert!(l.maybe_gc(due));
        assert_eq!(l.rl.len(), 0, "idle keys forgotten");
        l.check("k".into()).expect("ok");
        assert!(!l.maybe_gc(due + GC_EVERY / 2));
        assert!(l.maybe_gc(due + GC_EVERY));
    }

    #[test]
    fn known_pairs_expire_and_evict_least_recently_used() {
        let k = KnownPairs::with_capacity(3);
        let t0 = Instant::now();
        k.insert("a".into(), t0);
        assert!(k.contains("a", t0));
        assert!(!k.contains("b", t0));
        assert!(!k.contains("a", t0 + KNOWN_TTL), "expired");
        k.insert("a".into(), t0);
        k.insert("b".into(), t0);
        k.insert("c".into(), t0);
        assert!(k.contains("a", t0), "use refreshes recency");
        k.insert("d".into(), t0);
        assert_eq!(k.len(), 3, "bounded");
        assert!(k.contains("d", t0), "full: a new pair is still remembered");
        assert!(!k.contains("b", t0), "least recently used evicted");
        assert!(k.contains("a", t0) && k.contains("c", t0));
    }

    /// Review round 3 R3-2: mass customer registrations / logins cannot evict staff pairs nor stop new
    /// staff pairs from being remembered (separate, LRU-bounded stores).
    #[test]
    fn customer_churn_cannot_switch_off_staff_known_pairs() {
        let l = Limits::new(&Config {
            rate_login_ip_per_min: 0,
            rate_login_account_per_min: 0,
            rate_login_account_global_per_min: 1,
            ..Config::default()
        });
        let ip = |s: &str| ClientIp(s.to_owned());
        l.login_succeeded(&ip("9.9.9.9"), "staff:s", "owner@x");
        for i in 0..=KNOWN_CUSTOMERS_MAX {
            l.login_succeeded(&ip(&format!("c{i}")), "customer:s", &format!("{i}@x"));
        }
        assert!(l.known.customers.len() <= KNOWN_CUSTOMERS_MAX);
        // a staff member logging in from a new address after the churn is remembered too
        l.login_succeeded(&ip("8.8.8.8"), "staff:s", "clerk@x");
        assert!(l.login(&ip("6.6.6.6"), "staff:s", "owner@x").is_ok());
        assert!(l.login(&ip("6.6.6.7"), "staff:s", "clerk@x").is_ok());
        assert!(matches!(
            l.login(&ip("6.6.6.8"), "staff:s", "owner@x"),
            Err(Error::RateLimited)
        ));
        assert!(matches!(
            l.login(&ip("6.6.6.8"), "staff:s", "clerk@x"),
            Err(Error::RateLimited)
        ));
        assert!(
            l.login(&ip("9.9.9.9"), "staff:s", "owner@x").is_ok(),
            "owner still known"
        );
        assert!(
            l.login(&ip("8.8.8.8"), "staff:s", "clerk@x").is_ok(),
            "clerk remembered"
        );
    }
}
