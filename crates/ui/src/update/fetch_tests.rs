//! The fetch layer's tests. The old names are kept: each is a behaviour the
//! old interface's `update/fetch.rs` and `tests/filters.rs` pinned.

use std::net::IpAddr;
use std::time::{Duration, Instant};

// The functions these tests are named after are reached as `super::…`, so a
// test and the function it tests never share one name in one scope.
use super::{fetch_with, resolve_fetch_redirect, FetchError, Response};

fn public(_host: &str) -> Result<Vec<IpAddr>, String> {
    Ok(vec!["93.184.216.34".parse().expect("ip parses")])
}

fn internal(_host: &str) -> Result<Vec<IpAddr>, String> {
    Ok(vec!["127.0.0.1".parse().expect("ip parses")])
}

fn dead(_host: &str) -> Result<Vec<IpAddr>, String> {
    Err("no such host".to_owned())
}

/// The URLs a recording transport was asked for.
pub(crate) type FetchLog = std::rc::Rc<std::cell::RefCell<Vec<String>>>;

/// A transport that answers from `answer` and records every URL it is asked
/// for. Nothing here touches a network: the request the policy refused is the
/// one that must never reach a transport, which is what the log proves.
fn recording(
    mut answer: impl FnMut(&str) -> Response,
) -> (
    FetchLog,
    impl FnMut(&str, &[IpAddr]) -> Result<Response, FetchError>,
) {
    let fetched = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = fetched.clone();
    let transport = move |url: &str, _resolved: &[IpAddr]| {
        log.borrow_mut().push(url.to_owned());
        Ok(answer(url))
    };
    (fetched, transport)
}

/// The URLs a [`recording`] transport was asked for, in order.
fn asked(fetched: &std::cell::RefCell<Vec<String>>) -> Vec<String> {
    fetched.borrow().clone()
}

fn response(status: u16, location: Option<&str>, body: &str) -> Response {
    Response {
        status,
        location: location.map(str::to_owned),
        userinfo: None,
        body: body.as_bytes().to_vec(),
    }
}

#[test]
fn redirects_resolve_dot_relative_and_protocol_relative_locations() {
    assert_eq!(
        resolve_fetch_redirect("https://example.com/a/sub.txt", "./latest"),
        Some("https://example.com/a/latest".to_owned())
    );
    assert_eq!(
        resolve_fetch_redirect("https://example.com/a/sub.txt", "latest"),
        Some("https://example.com/a/latest".to_owned())
    );
    assert_eq!(
        resolve_fetch_redirect("https://example.com/a/b", "../c"),
        Some("https://example.com/c".to_owned())
    );
    assert_eq!(
        resolve_fetch_redirect("https://example.com/a", "//cdn.host/file"),
        Some("https://cdn.host/file".to_owned())
    );
    assert_eq!(
        resolve_fetch_redirect("https://example.com/a?x=1", "?y=2"),
        Some("https://example.com/a?y=2".to_owned())
    );
    assert_eq!(
        resolve_fetch_redirect("https://example.com/a", "/b/d/../c?y=2"),
        Some("https://example.com/b/c?y=2".to_owned())
    );
    assert_eq!(
        resolve_fetch_redirect("https://example.com/a", "javascript:alert(1)"),
        None
    );
}

#[test]
fn hanging_resolver_stops_at_the_resolve_deadline() {
    fn hanging(_host: &str) -> Result<Vec<IpAddr>, String> {
        std::thread::sleep(Duration::from_millis(300));
        Ok(vec!["93.184.216.34".parse().expect("ip parses")])
    }
    let started = Instant::now();
    let resolved =
        super::resolve_host_within("slow.example.com", hanging, Duration::from_millis(50));
    assert!(
        resolved.is_empty(),
        "the deadline abandons the lookup: {resolved:?}"
    );
    assert!(
        started.elapsed() < Duration::from_millis(250),
        "bounded wait, took {:?}",
        started.elapsed()
    );
}

/// Old `src/update/fetch.rs`: a lookup that answers gives its addresses, and
/// one that fails gives none, never a panic.
#[test]
fn resolve_host_within() {
    assert_eq!(
        super::resolve_host_within("example.com", public, Duration::from_secs(5)),
        vec!["93.184.216.34".parse::<IpAddr>().expect("ip parses")]
    );
    assert!(
        super::resolve_host_within("nowhere.invalid", dead, Duration::from_secs(5)).is_empty(),
        "a failed lookup is no address"
    );
}

/// Old `src/update/fetch.rs`: the resolver the fetch uses resolves a literal.
#[test]
fn resolve_subscription_host() {
    let resolved = super::resolve_subscription_host("127.0.0.1").expect("loopback resolves");
    assert!(resolved.contains(&IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)));
}

/// Old `src/update/fetch.rs`: the one header every request carries, a static
/// per-release identity and nothing about the device.
#[test]
fn user_agent_header() {
    let header = super::user_agent_header();
    assert!(header.starts_with("ManyProxy/"), "{header}");
    assert_eq!(header, format!("ManyProxy/{}", manyproxy_core::APP_VERSION));
    assert!(!header.contains(char::is_whitespace), "one token: {header}");
    for tell in ["hwid", "device", "host", "mac", "Windows", "x86"] {
        assert!(
            !header
                .to_ascii_lowercase()
                .contains(&tell.to_ascii_lowercase()),
            "no device identifier in the UA: {header}"
        );
    }
}

/// Old `src/update/fetch.rs`: which statuses follow by hand.
#[test]
fn is_fetch_redirect() {
    for code in [301, 302, 303, 307, 308] {
        assert!(super::is_fetch_redirect(code), "{code} follows by hand");
    }
    for code in [200, 204, 300, 304, 404, 500] {
        assert!(!super::is_fetch_redirect(code), "{code} is not a redirect");
    }
}

/// Old `tests/filters.rs`: the redirect table's other rows: an absolute
/// reference keeps the server's spelling, a root-relative one keeps the
/// port, and another scheme, an empty reference or a non-URL is refused.
#[test]
fn t48_resolve_fetch_redirect_table() {
    assert_eq!(
        resolve_fetch_redirect(
            "https://example.com/sub.txt",
            "https://cdn.example.com/sub.txt"
        ),
        Some("https://cdn.example.com/sub.txt".to_owned())
    );
    assert_eq!(
        resolve_fetch_redirect("https://example.com/a/sub.txt", "/b/sub.txt"),
        Some("https://example.com/b/sub.txt".to_owned())
    );
    assert_eq!(
        resolve_fetch_redirect("https://example.com:8443/a", "/b"),
        Some("https://example.com:8443/b".to_owned())
    );
    assert_eq!(
        resolve_fetch_redirect("https://example.com/a", "b/sub.txt"),
        Some("https://example.com/b/sub.txt".to_owned())
    );
    assert_eq!(
        resolve_fetch_redirect("https://example.com/a", "../sub.txt"),
        Some("https://example.com/sub.txt".to_owned())
    );
    for (current, location) in [
        ("https://example.com/a", "ftp://example.com/sub.txt"),
        ("https://example.com/a", "file:///etc/passwd"),
        ("https://example.com/a", ""),
        ("https://example.com/a", "   "),
        ("not-a-url", "/b"),
        ("https://", "/b"),
    ] {
        assert_eq!(
            resolve_fetch_redirect(current, location),
            None,
            "{current} + {location} is refused"
        );
    }
}

/// Old `tests/filters.rs`: whitespace is trimmed, an upper-case scheme is
/// kept as the server wrote it, and `https:/host` is not a scheme.
#[test]
fn t48_resolve_fetch_redirect_edges() {
    assert_eq!(
        resolve_fetch_redirect("https://example.com/a/sub.txt", "  /b/sub.txt  "),
        Some("https://example.com/b/sub.txt".to_owned())
    );
    assert_eq!(
        resolve_fetch_redirect("https://example.com/a", "HTTPS://cdn.example.com/sub.txt"),
        Some("HTTPS://cdn.example.com/sub.txt".to_owned())
    );
    assert_eq!(
        resolve_fetch_redirect("https://example.com:8443/a/b?x=1", "/c?y=2"),
        Some("https://example.com:8443/c?y=2".to_owned())
    );
    assert_eq!(
        resolve_fetch_redirect("https://example.com/a", "https:/cdn.example.com/x"),
        None
    );
}

/// The transport over plain HTTP. A scheme it cannot speak is refused before
/// anything is sent: no socket is opened for an `https://` URL. When a TLS
/// client lands this test turns into the old assertion, that the `https`
/// hop is followed.
#[test]
fn https_is_refused_before_any_socket() {
    let (fetched, transport) = recording(|_| response(200, None, "must never fetch"));
    let error = fetch_with("https://example.com/sub.txt", public, transport)
        .expect_err("https has no client yet");
    assert!(
        matches!(error, FetchError::Unsupported(ref scheme) if scheme == "https"),
        "{error:?}"
    );
    assert!(
        asked(&fetched).is_empty(),
        "nothing was sent: {:?}",
        asked(&fetched)
    );
    assert!(
        error.message().contains("no TLS client"),
        "the user is told why: {}",
        error.message()
    );
}

/// Old `tests/filters.rs`: a redirect into the local network is refused at
/// the gate, and the hop is never fetched.
#[test]
fn t48_fetch_redirect_to_internal_blocked_without_fetch() {
    let (fetched, transport) = recording(|url| {
        if url == "http://example.com/sub.txt" {
            response(302, Some("http://127.0.0.1/evil"), "")
        } else {
            response(200, None, "must never fetch")
        }
    });
    let error = fetch_with("http://example.com/sub.txt", public, transport)
        .expect_err("internal redirect blocked");
    assert!(error.message().contains("internal"), "{}", error.message());
    assert_eq!(
        asked(&fetched),
        ["http://example.com/sub.txt".to_owned()],
        "the evil hop is never fetched"
    );
}

/// Old `tests/filters.rs`: the short form of a loopback literal is the same
/// refusal, caught by the policy and not by the transport.
#[test]
fn t48_fetch_short_form_literal_redirect_blocked_without_fetch() {
    let (fetched, transport) = recording(|url| {
        if url == "http://example.com/sub.txt" {
            response(302, Some("http://2130706433/evil"), "")
        } else {
            response(200, None, "must never fetch")
        }
    });
    let error = fetch_with("http://example.com/sub.txt", public, transport)
        .expect_err("short-form internal redirect blocked");
    assert!(error.message().contains("internal"), "{}", error.message());
    assert_eq!(asked(&fetched).len(), 1, "the evil hop is never fetched");
}

/// Old `tests/filters.rs`: a host that resolves inside the network, or does
/// not resolve at all, fails closed before any request.
#[test]
fn t48_fetch_resolved_internal_and_dead_hosts_block_without_fetch() {
    let (fetched, transport) = recording(|_| response(200, None, "unreachable"));
    let error = fetch_with("http://rebind.example.com/sub.txt", internal, transport)
        .expect_err("rebind to loopback blocked");
    assert!(error.message().contains("internal"), "{}", error.message());
    assert!(asked(&fetched).is_empty(), "blocked before any fetch");

    let (fetched, transport) = recording(|_| response(200, None, "unreachable"));
    let error = fetch_with("http://dead.example.com/sub.txt", dead, transport)
        .expect_err("unresolvable host fails closed");
    assert!(error.message().contains("resolve"), "{}", error.message());
    assert!(asked(&fetched).is_empty(), "blocked before any fetch");
}

/// Old `tests/filters.rs`: a public redirect is followed once, and a direct
/// internal URL never reaches the transport.
///
/// The old test redirected to `https://`. This build has no TLS client, so
/// the second hop here stays on `http`: the property under test is that the
/// loop resolves and fetches the hop, which is the same on either scheme.
#[test]
fn t48_fetch_redirect_to_public_followed_once() {
    let (fetched, transport) = recording(|url| {
        if url == "http://example.com/sub.txt" {
            response(302, Some("http://cdn.example.com/sub.txt"), "")
        } else {
            response(200, None, "cdn-body")
        }
    });
    let got = fetch_with("http://example.com/sub.txt", public, transport)
        .expect("a public redirect is followed");
    assert_eq!(got.body, "cdn-body");
    assert_eq!(
        asked(&fetched),
        [
            "http://example.com/sub.txt".to_owned(),
            "http://cdn.example.com/sub.txt".to_owned(),
        ],
        "both hops went out, in order, once each"
    );
    assert_eq!(got.quota, None, "no header means no quota");

    let (fetched, transport) = recording(|_| response(200, None, "unreachable"));
    let error = fetch_with("http://127.0.0.1/direct", public, transport)
        .expect_err("direct internal blocked");
    assert!(error.message().contains("internal"), "{}", error.message());
    assert!(asked(&fetched).is_empty(), "blocked before any fetch");
}

/// Old `tests/filters.rs`: a loop is bounded at the initial request plus five
/// hops, and a redirect without a location is loud.
#[test]
fn t48_fetch_redirect_loop_bounded_and_locationless_loud() {
    let (fetched, transport) =
        recording(|_| response(302, Some("http://example.com/elsewhere"), ""));
    let error =
        fetch_with("http://example.com/sub.txt", public, transport).expect_err("loop bounded");
    assert!(
        error.message().contains("too many redirects"),
        "{}",
        error.message()
    );
    assert_eq!(
        asked(&fetched).len(),
        6,
        "initial plus five hops, then give up"
    );

    let (_fetched, transport) = recording(|_| response(302, None, ""));
    let error = fetch_with("http://example.com/sub.txt", public, transport)
        .expect_err("location-less redirect fails");
    assert!(
        error.message().contains("bad redirect"),
        "{}",
        error.message()
    );
}

/// A body that arrives is the body, and the quota header rides with it.
#[test]
fn a_body_and_its_quota_header_come_back() {
    let (fetched, transport) = recording(|_| Response {
        status: 200,
        location: None,
        userinfo: Some("upload=7; download=8; total=100".to_owned()),
        body: b"vless://x".to_vec(),
    });
    let got = fetch_with("http://example.com/sub.txt", public, transport).expect("fetches");
    assert_eq!(asked(&fetched).len(), 1);
    assert_eq!(got.body, "vless://x");
    let quota = got.quota.expect("the header parses");
    assert_eq!((quota.used, quota.total), (Some(15), Some(100)));
}

/// A status that is not a success or a redirect is the server's answer, said
/// with its code.
#[test]
fn a_failed_status_names_the_code() {
    let (_fetched, transport) = recording(|_| response(404, None, "nope"));
    let error = fetch_with("http://example.com/sub.txt", public, transport).expect_err("404");
    assert!(
        error.message().contains("status 404"),
        "{}",
        error.message()
    );
}

/// The response parser: a chunked body is reassembled, a compressed one is
/// refused rather than handed back as bytes that are not the text.
#[test]
fn parse_response() {
    let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nSubscription-Userinfo: upload=1; total=9\r\n\r\n5\r\nhello\r\n3\r\n wo\r\n0\r\n\r\n";
    let parsed = super::parse_response(raw).expect("chunked parses");
    assert_eq!(parsed.status, 200);
    assert_eq!(parsed.body, b"hello wo");
    assert_eq!(parsed.userinfo.as_deref(), Some("upload=1; total=9"));

    let raw = b"HTTP/1.1 302 Found\r\nLocation:  /next \r\n\r\n";
    let parsed = super::parse_response(raw).expect("redirect parses");
    assert_eq!(parsed.status, 302);
    assert_eq!(parsed.location.as_deref(), Some("/next"));

    let raw = b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\n\r\n\x1f\x8b";
    assert!(
        super::parse_response(raw).is_err(),
        "a compressed body is refused"
    );

    let raw = b"HTTP/1.1 200 OK\r\n\r\nplain";
    let parsed = super::parse_response(raw).expect("plain parses");
    assert_eq!(parsed.body, b"plain");

    assert!(
        super::parse_response(b"garbage").is_err(),
        "no head, no response"
    );
}

/// The request target keeps the query and defaults the path.
#[test]
fn http_url() {
    let url = super::HttpUrl::parse("http://example.com:8080/a/b?x=1#frag").expect("parses");
    assert_eq!(url.authority, "example.com:8080");
    assert_eq!(url.port, 8080);
    assert_eq!(url.target(), "/a/b?x=1");
    let url = super::HttpUrl::parse("http://example.com").expect("parses");
    assert_eq!(url.port, 80);
    assert_eq!(url.target(), "/");
    let url = super::HttpUrl::parse("http://[::1]:9000/sub").expect("parses");
    assert_eq!(url.port, 9000);
    assert_eq!(url.authority, "[::1]:9000");
    assert!(super::HttpUrl::parse("ftp://example.com/x").is_none());
    assert!(super::HttpUrl::parse("http://").is_none());
}
