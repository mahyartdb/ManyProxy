//! The fetch layer: one request for a subscription body.
//!
//! Belongs: the transport, the redirect loop, the resolver deadline and the
//! request's own errors. Not here: what a body means (`manyproxy_core::
//! import_subscription_body`), what a refresh does to the library
//! (`Store::refresh_with_body_running`), or when one runs (the worker).
//!
//! The URL parsing, the redirect handling and the resolver deadline were the
//! old interface's too (`update/fetch.rs`, over gpui's `http_client` and
//! `http::Uri`). The policy they answer to is core's: `subscription_fetch_
//! policy` and `subscription_fetch_policy_resolved` gate every hop, and
//! `SUBSCRIPTION_MAX_BYTES`, `SUBSCRIPTION_TIMEOUT_SECS` and
//! `SUBSCRIPTION_MAX_REDIRECTS` bound the request.
//!
//! The transport is `ureq` with rustls, configured so ureq itself never
//! resolves, connects or follows: the resolver hands back the addresses the
//! policy already validated, redirects are followed by hand in
//! [`fetch_with`], and every hop re-runs the gates.

use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::t;
use crate::tf;
use manyproxy_core::{
    parse_subscription_userinfo, subscription_fetch_policy, subscription_fetch_policy_resolved,
    subscription_url_host, SubscriptionFetchPolicy, APP_VERSION, SUBSCRIPTION_MAX_BYTES,
    SUBSCRIPTION_MAX_REDIRECTS, SUBSCRIPTION_TIMEOUT_SECS,
};
use ureq::config::Config;
use ureq::http::Uri;
use ureq::unversioned::resolver::{ResolvedSocketAddrs, Resolver as UreqResolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use ureq::{Agent, Error as UreqError};

/// One answer: the body as text, and the quota the server reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    pub body: String,
    pub quota: Option<manyproxy_core::SubscriptionQuota>,
}

/// Why a request brought nothing back. Each is a sentence the user can act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    /// Core's policy refused the URL before anything was sent.
    Blocked(String),
    /// The transport cannot speak the URL's scheme.
    Unsupported(String),
    /// The request went out and no answer came, or a broken one did.
    Failed(String),
}

impl FetchError {
    pub fn message(&self) -> String {
        match self {
            FetchError::Blocked(reason) => (*reason).clone(),
            FetchError::Unsupported(scheme) => tf!("fetch.unsupported", scheme = scheme),
            FetchError::Failed(reason) => (*reason).clone(),
        }
    }
}

/// A function that resolves a host, so a test can hand in its own.
pub type Resolver = fn(&str) -> Result<Vec<IpAddr>, String>;

/// `std`'s resolver, as the fetch uses it.
pub fn resolve_subscription_host(host: &str) -> Result<Vec<IpAddr>, String> {
    (host, 0u16)
        .to_socket_addrs()
        .map(|addrs| addrs.map(|addr| addr.ip()).collect())
        .map_err(|_| "subscription host does not resolve".to_owned())
}

/// A lookup that has not answered by now is treated as unresolved, which the
/// policy turns into a refusal: a black-holed resolver must never hold a
/// refresh open.
pub const RESOLVE_TIMEOUT: Duration = Duration::from_secs(5);

/// Resolves `host` on `resolver`, giving up at `timeout`.
///
/// `std`'s resolver cannot be cancelled, so one shared worker owns every
/// lookup and the caller stops waiting at its deadline: a stall costs no
/// threads, however many refreshes hang behind it.
pub fn resolve_host_within(host: &str, resolver: Resolver, timeout: Duration) -> Vec<IpAddr> {
    let (tx, rx) = mpsc::channel();
    if resolver_sender()
        .send((host.to_owned(), resolver, tx))
        .is_err()
    {
        return Vec::new();
    }
    rx.recv_timeout(timeout).unwrap_or_default()
}

type ResolveRequest = (String, Resolver, mpsc::Sender<Vec<IpAddr>>);

fn resolver_sender() -> &'static mpsc::Sender<ResolveRequest> {
    static SENDER: std::sync::OnceLock<mpsc::Sender<ResolveRequest>> = std::sync::OnceLock::new();
    SENDER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<ResolveRequest>();
        std::thread::spawn(move || {
            while let Ok((host, resolver, reply)) = rx.recv() {
                let addrs = resolver(&host).unwrap_or_default();
                let _ = reply.send(addrs);
            }
        });
        tx
    })
}

/// Every request carries `User-Agent: ManyProxy/<version>`: a static,
/// per-release identifier and no device identity.
pub fn user_agent_header() -> String {
    format!("ManyProxy/{APP_VERSION}")
}

pub fn is_fetch_redirect(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

/// Fetches `url`: policy gate and resolve at every hop, redirects followed by
/// hand, the body capped, the whole request bounded by core's timeout.
pub fn fetch_subscription(url: &str) -> Result<Fetched, FetchError> {
    fetch_with(url, resolve_subscription_host, get)
}

/// One hop's answer: the status, the `Location` header if any, the
/// `Subscription-Userinfo` header if any, and the body.
#[derive(Debug)]
pub struct Response {
    pub status: u16,
    pub location: Option<String>,
    pub userinfo: Option<String>,
    pub body: Vec<u8>,
}

/// The redirect loop, with its resolver and its transport as arguments so a
/// test drives every branch without a network. The transport is `FnMut`, so
/// a test's recording transport may keep a log.
fn fetch_with(
    url: &str,
    resolver: Resolver,
    mut transport: impl FnMut(&str, &[IpAddr]) -> Result<Response, FetchError>,
) -> Result<Fetched, FetchError> {
    let deadline = Instant::now() + Duration::from_secs(SUBSCRIPTION_TIMEOUT_SECS);
    let mut current = url.trim().to_owned();
    for _ in 0..=SUBSCRIPTION_MAX_REDIRECTS {
        if let Some(scheme) = unsupported_scheme(&current) {
            return Err(FetchError::Unsupported(scheme));
        }
        if let SubscriptionFetchPolicy::Block { reason } = subscription_fetch_policy(&current) {
            return Err(FetchError::Blocked(reason.to_owned()));
        }
        let resolved = subscription_url_host(&current)
            .map(|host| resolve_host_within(&host, resolver, RESOLVE_TIMEOUT))
            .unwrap_or_default();
        if let SubscriptionFetchPolicy::Block { reason } =
            subscription_fetch_policy_resolved(&current, &resolved)
        {
            return Err(FetchError::Blocked(reason.to_owned()));
        }
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err(FetchError::Failed(t!("fetch.timed-out").to_owned()));
        };
        if remaining.is_zero() {
            return Err(FetchError::Failed(t!("fetch.timed-out").to_owned()));
        }
        let response = transport(&current, &resolved)?;
        if is_fetch_redirect(response.status) {
            match response
                .location
                .as_deref()
                .and_then(|location| resolve_fetch_redirect(&current, location))
            {
                Some(next) => {
                    current = next;
                    continue;
                }
                None => {
                    return Err(FetchError::Failed(
                        t!("fetch.failed.bad-redirect").to_owned(),
                    ));
                }
            }
        }
        if !(200..300).contains(&response.status) {
            return Err(FetchError::Failed(tf!(
                "fetch.failed.status",
                status = response.status
            )));
        }
        let body = String::from_utf8(response.body)
            .map_err(|_| FetchError::Failed(t!("fetch.body-not-utf8").to_owned()))?;
        return Ok(Fetched {
            body,
            quota: response
                .userinfo
                .as_deref()
                .and_then(parse_subscription_userinfo),
        });
    }
    Err(FetchError::Failed(
        t!("fetch.failed.too-many-redirects").to_owned(),
    ))
}

/// The scheme of a URL the transport cannot speak, lower-cased. `ureq` speaks
/// both `http` and `https`; every other scheme is refused before any socket.
fn unsupported_scheme(url: &str) -> Option<String> {
    let (scheme, _) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    (!matches!(scheme.as_str(), "http" | "https")).then_some(scheme)
}

/// A resolver that never looks a host up: it hands back the addresses the
/// policy gate already validated, so a second DNS lookup cannot swap the
/// target between the gate and the socket. The port comes from the hop's URI.
struct PinnedResolver {
    resolved: Arc<Mutex<Vec<IpAddr>>>,
}

impl std::fmt::Debug for PinnedResolver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PinnedResolver").finish()
    }
}

impl UreqResolver for PinnedResolver {
    fn resolve(
        &self,
        uri: &Uri,
        _config: &Config,
        _timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, UreqError> {
        let port = uri
            .port_u16()
            .or_else(|| match uri.scheme_str() {
                Some("https") => Some(443),
                Some("http") => Some(80),
                _ => None,
            })
            .ok_or(UreqError::BadUri("url has no port to dial".to_owned()))?;
        let ips = self
            .resolved
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        let mut addrs = UreqResolver::empty(self);
        for ip in ips {
            addrs.push(SocketAddr::new(ip, port));
        }
        if addrs.is_empty() {
            return Err(UreqError::HostNotFound);
        }
        Ok(addrs)
    }
}

/// One HTTP GET through `ureq` (rustls for `https`, plain TCP for `http`),
/// to the addresses the policy allowed. Both schemes ride the same agent:
/// rustls wraps only what the hop's scheme asks for.
fn get(url: &str, resolved: &[IpAddr]) -> Result<Response, FetchError> {
    let failed = |what: String| FetchError::Failed(tf!("fetch.failed", what = what));
    if resolved.is_empty() {
        return Err(failed(t!("fetch.no-address").to_owned()));
    }
    let pinned = Arc::new(Mutex::new(resolved.to_vec()));
    let connector = DefaultConnector::default();
    let agent = Agent::with_parts(
        transport_config(),
        connector,
        PinnedResolver { resolved: pinned },
    );
    let mut response = agent
        .get(url)
        .header("user-agent", user_agent_header())
        .call()
        .map_err(|error| failed(ureq_error_text(&error)))?;
    let userinfo = response
        .headers()
        .get("subscription-userinfo")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let location = response
        .headers()
        .get("location")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let status = response.status().as_u16();
    // The limit reads one byte past the cap, so an oversized body is refused
    // here rather than buffered whole.
    let body: Vec<u8> = response
        .body_mut()
        .with_config()
        .limit(SUBSCRIPTION_MAX_BYTES as u64)
        .read_to_vec()
        .map_err(|error| failed(ureq_error_text(&error)))?;
    Ok(Response {
        status,
        location,
        userinfo,
        body,
    })
}

/// The agent's bounds: no redirect of its own (the loop above owns those), no
/// 4xx/5xx as errors (the loop says the code), and the whole hop inside the
/// budget the redirect loop computed.
fn transport_config() -> Config {
    Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(SUBSCRIPTION_TIMEOUT_SECS)))
        .timeout_recv_response(Some(Duration::from_secs(SUBSCRIPTION_TIMEOUT_SECS)))
        .timeout_recv_body(Some(Duration::from_secs(SUBSCRIPTION_TIMEOUT_SECS)))
        .build()
}

fn ureq_error_text(error: &UreqError) -> String {
    match error {
        UreqError::StatusCode(status) => tf!("fetch.failed.status", status = status),
        UreqError::Timeout(_) => t!("fetch.timed-out").to_owned(),
        UreqError::HostNotFound => t!("fetch.no-address").to_owned(),
        UreqError::BodyExceedsLimit(_) => t!("fetch.body-too-large").to_owned(),
        other => format!("ureq: {other}"),
    }
}

/// The `Location` of a redirect, resolved against the URL that was fetched.
/// Dot-relative, root-relative, query-only and protocol-relative references
/// all resolve; a reference with another scheme is refused.
pub fn resolve_fetch_redirect(current_url: &str, location: &str) -> Option<String> {
    let base = parse_http_url(current_url.trim())?;
    // A fragment never goes back to the server, and the next request would
    // refuse one anyway: the reference is resolved without it.
    let reference = location.trim().split('#').next().unwrap_or("");
    if reference.is_empty() {
        return None;
    }
    if let Some(scheme) = reference_scheme(reference) {
        if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
            return None;
        }
        return parse_http_url(reference).map(|_| reference.to_owned());
    }
    if let Some(network_path) = reference.strip_prefix("//") {
        let (authority, path, query) = split_authority(network_path)?;
        return Some(build_url(
            base.scheme,
            authority,
            &remove_dot_segments(path),
            query,
        ));
    }
    if reference.starts_with('/') {
        let (path, query) = split_path_query(reference);
        return Some(build_url(
            base.scheme,
            base.authority,
            &remove_dot_segments(path),
            query,
        ));
    }
    if let Some(query) = reference.strip_prefix('?') {
        return Some(build_url(
            base.scheme,
            base.authority,
            base.path,
            Some(query),
        ));
    }
    let (path, query) = split_path_query(reference);
    let base_dir = match base.path.rfind('/') {
        Some(slash) => &base.path[..=slash],
        None => "/",
    };
    Some(build_url(
        base.scheme,
        base.authority,
        &remove_dot_segments(&format!("{base_dir}{path}")),
        query,
    ))
}

struct Url<'a> {
    scheme: &'a str,
    authority: &'a str,
    path: &'a str,
}

fn parse_http_url(url: &str) -> Option<Url<'_>> {
    let (scheme, rest) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let rest = rest.split('#').next().unwrap_or("");
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let authority = &rest[..end];
    if authority.is_empty() {
        return None;
    }
    let path = rest[end..].split('?').next().unwrap_or("");
    Some(Url {
        scheme,
        authority,
        path,
    })
}

fn reference_scheme(reference: &str) -> Option<&str> {
    let colon = reference.find(':')?;
    // A colon after a slash, a question mark or an at-sign is in the path,
    // the query or the userinfo, not a scheme.
    if reference[..colon].contains(['/', '?', '@']) {
        return None;
    }
    let scheme = &reference[..colon];
    let mut chars = scheme.chars();
    if !chars.next()?.is_ascii_alphabetic() {
        return None;
    }
    chars
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        .then_some(scheme)
}

fn split_authority(value: &str) -> Option<(&str, &str, Option<&str>)> {
    let end = value.find(['/', '?']).unwrap_or(value.len());
    let authority = &value[..end];
    if authority.is_empty() {
        return None;
    }
    let (path, query) = split_path_query(&value[end..]);
    Some((authority, path, query))
}

fn split_path_query(value: &str) -> (&str, Option<&str>) {
    match value.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (value, None),
    }
}

fn build_url(scheme: &str, authority: &str, path: &str, query: Option<&str>) -> String {
    match query {
        Some(query) => format!("{scheme}://{authority}{path}?{query}"),
        None => format!("{scheme}://{authority}{path}"),
    }
}

/// RFC 3986 §5.2.4. Empty segments normalise away; a percent-encoded dot is
/// not a segment and stays literal.
fn remove_dot_segments(path: &str) -> String {
    let absolute = path.starts_with('/');
    let trailing_slash = path.ends_with('/') || path.ends_with("/.") || path.ends_with("/..");
    let mut segments: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }
    let mut resolved = String::new();
    if absolute {
        resolved.push('/');
    }
    resolved.push_str(&segments.join("/"));
    if trailing_slash && !resolved.ends_with('/') {
        resolved.push('/');
    }
    resolved
}

#[cfg(test)]
#[path = "fetch_tests.rs"]
mod tests;
