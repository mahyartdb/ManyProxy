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
//! `shortcut: the transport is plain HTTP over `TcpStream`, so an `https://`
//! URL is refused with its reason until a TLS client lands, upgrade when
//! the crate takes an HTTP dependency.`

use std::io::{Read, Write};
use std::net::{IpAddr, TcpStream, ToSocketAddrs};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use manyproxy_core::{
    parse_subscription_userinfo, subscription_fetch_policy, subscription_fetch_policy_resolved,
    subscription_url_host, SubscriptionFetchPolicy, APP_VERSION, SUBSCRIPTION_MAX_BYTES,
    SUBSCRIPTION_MAX_REDIRECTS, SUBSCRIPTION_TIMEOUT_SECS,
};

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
            FetchError::Unsupported(scheme) => format!(
                "{scheme} links cannot be fetched yet. ManyProxy has no TLS client; paste the subscription's text instead."
            ),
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
        if let SubscriptionFetchPolicy::Block { reason } = subscription_fetch_policy(&current) {
            return Err(FetchError::Blocked(reason.to_owned()));
        }
        if let Some(scheme) = unsupported_scheme(&current) {
            return Err(FetchError::Unsupported(scheme));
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
            return Err(FetchError::Failed(
                "subscription fetch timed out".to_owned(),
            ));
        };
        if remaining.is_zero() {
            return Err(FetchError::Failed(
                "subscription fetch timed out".to_owned(),
            ));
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
                        "subscription fetch failed (bad redirect)".to_owned(),
                    ));
                }
            }
        }
        if !(200..300).contains(&response.status) {
            return Err(FetchError::Failed(format!(
                "subscription fetch failed (status {})",
                response.status
            )));
        }
        let body = String::from_utf8(response.body)
            .map_err(|_| FetchError::Failed("subscription body is not UTF-8".to_owned()))?;
        return Ok(Fetched {
            body,
            quota: response
                .userinfo
                .as_deref()
                .and_then(parse_subscription_userinfo),
        });
    }
    Err(FetchError::Failed(
        "subscription fetch failed (too many redirects)".to_owned(),
    ))
}

/// The scheme of a URL the transport cannot speak, lower-cased.
fn unsupported_scheme(url: &str) -> Option<String> {
    let (scheme, _) = url.split_once("://")?;
    (!scheme.eq_ignore_ascii_case("http")).then(|| scheme.to_ascii_lowercase())
}

/// One HTTP/1.1 GET over `TcpStream`, to the first address the policy allowed.
/// The core's own clash poll (`health.rs`) makes its loopback requests the
/// same way; this is that request with a host that is not loopback.
fn get(url: &str, resolved: &[IpAddr]) -> Result<Response, FetchError> {
    let parts = HttpUrl::parse(url)
        .ok_or_else(|| FetchError::Failed("subscription fetch failed (bad URL)".to_owned()))?;
    let failed = |what: &str| FetchError::Failed(format!("subscription fetch failed ({what})"));
    let addr = resolved.first().ok_or_else(|| failed("no address"))?;
    let mut stream = TcpStream::connect_timeout(
        &std::net::SocketAddr::new(*addr, parts.port),
        Duration::from_secs(SUBSCRIPTION_TIMEOUT_SECS),
    )
    .map_err(|error| failed(&format!("could not connect: {error}")))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(SUBSCRIPTION_TIMEOUT_SECS)))
        .ok();
    stream
        .set_write_timeout(Some(Duration::from_secs(SUBSCRIPTION_TIMEOUT_SECS)))
        .ok();
    let request = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: {}\r\nAccept: */*\r\nConnection: close\r\n\r\n",
        parts.target(),
        parts.authority,
        user_agent_header()
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|_| failed("could not send the request"))?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 16_384];
    loop {
        let read = stream.read(&mut chunk).map_err(|error| {
            if error.kind() == std::io::ErrorKind::TimedOut
                || error.kind() == std::io::ErrorKind::WouldBlock
            {
                FetchError::Failed("subscription fetch timed out".to_owned())
            } else {
                failed(&format!("read failed: {error}"))
            }
        })?;
        if read == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..read]);
        if buf.len() > SUBSCRIPTION_MAX_BYTES + 65_536 {
            return Err(FetchError::Failed("subscription body too large".to_owned()));
        }
    }
    parse_response(&buf)
}

/// Splits a raw response into its status, the two headers the fetch reads and
/// the body. Chunked bodies are reassembled; a compressed one is refused, as
/// the request sends no `Accept-Encoding`.
fn parse_response(raw: &[u8]) -> Result<Response, FetchError> {
    let failed = |what: &str| FetchError::Failed(format!("subscription fetch failed ({what})"));
    let end = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or_else(|| failed("malformed response"))?;
    let head = String::from_utf8_lossy(&raw[..end]);
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| failed("malformed response"))?;
    let mut location = None;
    let mut userinfo = None;
    let mut chunked = false;
    let mut encoded = false;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("location") {
            location = Some(value.to_owned());
        } else if name.eq_ignore_ascii_case("subscription-userinfo") {
            userinfo = Some(value.to_owned());
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            chunked = value.to_ascii_lowercase().contains("chunked");
        } else if name.eq_ignore_ascii_case("content-encoding")
            && !value.eq_ignore_ascii_case("identity")
        {
            encoded = true;
        }
    }
    if encoded {
        return Err(failed("compressed body"));
    }
    let body = &raw[end + 4..];
    let body = if chunked {
        unchunk(body).ok_or_else(|| failed("malformed chunked body"))?
    } else {
        body.to_vec()
    };
    if body.len() > SUBSCRIPTION_MAX_BYTES {
        return Err(FetchError::Failed("subscription body too large".to_owned()));
    }
    Ok(Response {
        status,
        location,
        userinfo,
        body,
    })
}

/// A chunked body joined: `<hex size>\r\n<bytes>\r\n` until a zero size.
fn unchunk(mut body: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let line_end = body.windows(2).position(|window| window == b"\r\n")?;
        let size_text = std::str::from_utf8(&body[..line_end]).ok()?;
        let size = usize::from_str_radix(size_text.split(';').next()?.trim(), 16).ok()?;
        body = &body[line_end + 2..];
        if size == 0 {
            return Some(out);
        }
        if body.len() < size {
            return None;
        }
        out.extend_from_slice(&body[..size]);
        body = &body[size..];
        body = body.strip_prefix(b"\r\n")?;
    }
}

struct HttpUrl<'a> {
    authority: &'a str,
    path: &'a str,
    query: Option<&'a str>,
    port: u16,
}

impl<'a> HttpUrl<'a> {
    fn parse(url: &'a str) -> Option<HttpUrl<'a>> {
        let rest = url.trim();
        let (scheme, after) = rest.split_once("://")?;
        let default_port = match scheme.to_ascii_lowercase().as_str() {
            "http" => 80,
            "https" => 443,
            _ => return None,
        };
        let after = after.split('#').next()?;
        let end = after.find(['/', '?']).unwrap_or(after.len());
        let authority = &after[..end];
        if authority.is_empty()
            || authority.contains('@') && authority.rsplit('@').next().is_none_or(str::is_empty)
        {
            return None;
        }
        let port = authority
            .rsplit_once(':')
            .filter(|(host, _)| !host.is_empty() && !host.contains(']') || host.ends_with(']'))
            .and_then(|(_, port)| port.parse::<u16>().ok())
            .unwrap_or(default_port);
        let (path, query) = match after[end..].split_once('?') {
            Some((path, query)) => (path, Some(query)),
            None => (after[end..].split('?').next().unwrap_or(""), None),
        };
        Some(HttpUrl {
            authority,
            path,
            query,
            port,
        })
    }

    fn target(&self) -> String {
        let path = if self.path.is_empty() { "/" } else { self.path };
        match self.query {
            Some(query) => format!("{path}?{query}"),
            None => path.to_owned(),
        }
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
