//! The fetch layer's tests. The old names are kept: each is a behaviour the
//! old interface's `update/fetch.rs` and `tests/filters.rs` pinned.

use std::io::{Read as _, Write as _};
use std::net::{IpAddr, TcpListener};
use std::time::{Duration, Instant};

// The functions these tests are named after are reached as `super::…`, so a
// test and the function it tests never share one name in one scope.
use super::{fetch_with, resolve_fetch_redirect, FetchError};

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
    mut answer: impl FnMut(&str) -> super::Response,
) -> (
    FetchLog,
    impl FnMut(&str, &[IpAddr]) -> Result<super::Response, FetchError>,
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

fn response(status: u16, location: Option<&str>, body: &str) -> super::Response {
    super::Response {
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

/// With the `ureq` transport both web schemes pass the scheme gate and reach
/// the transport: an `https://` hop is followed exactly like an `http://` one.
/// A scheme neither speaks is refused before anything is sent.
#[test]
fn https_hops_are_fetched_and_other_schemes_refused() {
    let (fetched, transport) = recording(|_| response(200, None, "https-body"));
    let got = fetch_with("https://example.com/sub.txt", public, transport)
        .expect("https passes the scheme gate");
    assert_eq!(got.body, "https-body");
    assert_eq!(asked(&fetched), ["https://example.com/sub.txt".to_owned()]);

    let (fetched, transport) = recording(|_| response(200, None, "http-body"));
    let got = fetch_with("http://example.com/sub.txt", public, transport).expect("http fetches");
    assert_eq!(got.body, "http-body");
    assert_eq!(asked(&fetched), ["http://example.com/sub.txt".to_owned()]);
}

/// A scheme the transport cannot speak (`ftp`, `file`) is refused before any
/// socket, with the reason that names the scheme.
#[test]
fn non_web_schemes_are_refused_before_any_socket() {
    for url in ["ftp://example.com/sub.txt", "file:///etc/sub.txt"] {
        let (fetched, transport) = recording(|_| response(200, None, "must never fetch"));
        let error = fetch_with(url, public, transport).expect_err("unsupported scheme");
        assert!(
            matches!(error, FetchError::Unsupported(ref scheme) if url.to_ascii_lowercase().starts_with(&format!("{scheme}://"))),
            "{url}: {error:?}"
        );
        assert!(
            asked(&fetched).is_empty(),
            "nothing was sent: {:?}",
            asked(&fetched)
        );
    }
}

/// Old `tests/filters.rs`: a redirect into the local network is refused at
/// the gate, and the hop is never fetched. The same holds from an `https`
/// origin: TLS does not buy a pass into the loopback.
#[test]
fn t48_fetch_redirect_to_internal_blocked_without_fetch() {
    for (origin, location) in [
        ("http://example.com/sub.txt", "http://127.0.0.1/evil"),
        ("https://example.com/sub.txt", "http://127.0.0.1/evil"),
        ("https://example.com/sub.txt", "https://127.0.0.1/evil"),
    ] {
        let (fetched, transport) = recording(|url| {
            if url == origin {
                response(302, Some(location), "")
            } else {
                response(200, None, "must never fetch")
            }
        });
        let error = fetch_with(origin, public, transport).expect_err("internal redirect blocked");
        assert!(error.message().contains("internal"), "{}", error.message());
        assert_eq!(
            asked(&fetched),
            [origin.to_owned()],
            "the evil hop is never fetched"
        );
    }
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
#[test]
fn t48_fetch_redirect_to_public_followed_once() {
    let (fetched, transport) = recording(|url| {
        if url == "https://example.com/sub.txt" {
            response(302, Some("https://cdn.example.com/sub.txt"), "")
        } else {
            response(200, None, "cdn-body")
        }
    });
    let got = fetch_with("https://example.com/sub.txt", public, transport)
        .expect("a public redirect is followed");
    assert_eq!(got.body, "cdn-body");
    assert_eq!(
        asked(&fetched),
        [
            "https://example.com/sub.txt".to_owned(),
            "https://cdn.example.com/sub.txt".to_owned(),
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
    let (fetched, transport) = recording(|_| super::Response {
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

// --- The real ureq transport, against a local loopback server ---------------

/// One threaded test server: reads one request, answers with `reply`, and
/// records every request it saw. Loopback only: the policy gate keeps this
/// address away from `fetch_with`, which is why these tests drive `get`
/// directly.
struct TestServer {
    port: u16,
    requests: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

impl TestServer {
    fn start(reply: impl Into<Vec<u8>>) -> TestServer {
        let reply = reply.into();
        let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let listener = TcpListener::bind("127.0.0.1:0").expect("loopback bind");
        let port = listener.local_addr().expect("bound").port();
        let seen = requests.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut request = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    let read = match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(read) => read,
                    };
                    request.extend_from_slice(&chunk[..read]);
                    if request.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                if let Ok(mut seen) = seen.lock() {
                    seen.push(String::from_utf8_lossy(&request).into_owned());
                }
                let _ = stream.write_all(&reply);
                let _ = stream.flush();
            }
        });
        TestServer { port, requests }
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    fn resolved(&self) -> Vec<IpAddr> {
        vec![IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)]
    }

    /// Every request the server received, head only.
    fn saw(&self) -> Vec<String> {
        self.requests.lock().expect("no poison").clone()
    }
}

/// The real transport speaks HTTP/1.1 over the pinned address: a plain GET
/// goes out with `ManyProxy/…` as its user agent, comes back 200 with the
/// body, and the quota header is picked up case-insensitively.
#[test]
fn transport_fetches_loopback_get_with_user_agent_and_quota() {
    let server = TestServer::start(concat!(
        "HTTP/1.1 200 OK\r\n",
        "SUBSCRIPTION-USERINFO: upload=7; total=100\r\n",
        "Content-Length: 9\r\n",
        "Connection: close\r\n\r\n",
        "vless://x"
    ));
    let got = super::get(&server.url("/sub.txt"), &server.resolved()).expect("fetches");
    assert_eq!(got.status, 200);
    assert_eq!(got.body, b"vless://x");
    assert_eq!(
        got.userinfo.as_deref(),
        Some("upload=7; total=100"),
        "the quota header is picked up case-insensitively"
    );
    assert_eq!(got.location, None);
    let seen = server.saw();
    assert_eq!(seen.len(), 1, "one request: {seen:?}");
    assert!(
        seen[0].starts_with("GET /sub.txt HTTP/1.1\r\n"),
        "an HTTP/1.1 GET went out: {:?}",
        seen[0]
    );
    assert!(
        seen[0].to_ascii_lowercase().contains(&format!(
            "user-agent: {}",
            super::user_agent_header().to_ascii_lowercase()
        )),
        "the ManyProxy UA went out: {:?}",
        seen[0]
    );
}

/// The transport follows nothing itself: a 302 comes back as a redirect the
/// loop above resolves, and a non-2xx status is said with its code.
#[test]
fn transport_returns_redirect_and_status_untouched() {
    let redirect = TestServer::start(
        "HTTP/1.1 302 Found\r\nLocation: /next\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    );
    let got = super::get(&redirect.url("/a"), &redirect.resolved()).expect("redirect parses");
    assert_eq!(got.status, 302);
    assert_eq!(got.location.as_deref(), Some("/next"));

    let missing = TestServer::start(
        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    );
    let got = super::get(&missing.url("/a"), &missing.resolved()).expect("status parses");
    assert_eq!(got.status, 404);
}

/// A body bigger than `SUBSCRIPTION_MAX_BYTES` is refused, not buffered: the
/// server really sends the overlarge body and the transport stops at the cap.
#[test]
fn transport_refuses_oversized_body() {
    let big = manyproxy_core::SUBSCRIPTION_MAX_BYTES + 1024;
    let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {big}\r\nConnection: close\r\n\r\n");
    let mut reply = head.into_bytes();
    reply.extend(std::iter::repeat_n(b'a', big));
    let server = TestServer::start(reply);
    let error =
        super::get(&server.url("/big"), &server.resolved()).expect_err("over the cap is refused");
    assert!(error.message().contains("too large"), "{}", error.message());
}

/// No address to dial is the fetch's own error, said before any socket.
#[test]
fn transport_without_an_address_is_the_no_address_error() {
    let server =
        TestServer::start("HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    let error = super::get(&server.url("/a"), &[]).expect_err("no address");
    assert!(
        error.message().contains("no address"),
        "{}",
        error.message()
    );
}

/// The pinned resolver dials the policy's addresses, not a fresh lookup: the
/// port comes from the URL, the IP from the validated set.
#[test]
fn pinned_resolver_dials_the_validated_address_and_port() {
    use std::sync::Arc;
    let resolver = super::PinnedResolver {
        resolved: Arc::new(std::sync::Mutex::new(vec!["192.0.2.10"
            .parse()
            .expect("ip parses")])),
    };
    let config = ureq::config::Config::default();
    let timeout = ureq::unversioned::transport::NextTimeout::default();
    let uri: ureq::http::Uri = "https://example.com:8443/sub".parse().expect("parses");
    let addrs = ureq::unversioned::resolver::Resolver::resolve(&resolver, &uri, &config, timeout)
        .expect("the validated address");
    assert_eq!(
        addrs.to_vec(),
        vec![std::net::SocketAddr::new(
            "192.0.2.10".parse().expect("ip parses"),
            8443
        )]
    );

    let uri: ureq::http::Uri = "https://example.com/sub".parse().expect("parses");
    let addrs = ureq::unversioned::resolver::Resolver::resolve(&resolver, &uri, &config, timeout)
        .expect("the default https port");
    assert_eq!(addrs[0].port(), 443);
}

/// An empty pinned set is a refusal, so a hop can never dial blind.
#[test]
fn pinned_resolver_with_no_addresses_refuses() {
    use std::sync::Arc;
    let resolver = super::PinnedResolver {
        resolved: Arc::new(std::sync::Mutex::new(Vec::new())),
    };
    let config = ureq::config::Config::default();
    let timeout = ureq::unversioned::transport::NextTimeout::default();
    let uri: ureq::http::Uri = "http://example.com/".parse().expect("parses");
    let error = ureq::unversioned::resolver::Resolver::resolve(&resolver, &uri, &config, timeout)
        .expect_err("no addresses");
    assert!(matches!(error, ureq::Error::HostNotFound), "{error:?}");
}
