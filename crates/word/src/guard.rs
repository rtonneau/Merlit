//! Who may ask the Word service: only its own page. The service runs all day and any web page the user visits
//! can send requests to loopback, so each request must show where it comes from.
//!
//! - Every request names `localhost:<port>` as its host: a foreign name that points at 127.0.0.1 does not.
//! - An `Origin` and a `Sec-Fetch-Site`, which the browser sets and a page cannot, must be this origin's. The
//!   page and its files are also given to a request without them (Word's own, for the page and the icons): they
//!   hold nothing of the user.
//! - `/api` needs the proof: the own `Origin`, or `Sec-Fetch-Site: same-origin` (the browser sends no `Origin`
//!   with a same-origin GET).
//!
//! The guard of the Dashboard is another one: it also serves programs that send neither header.

use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use merlit_cli::word::Address;

/// Allowed besides the own files: Microsoft's office.js, which Word demands from its own server, with the
/// script that one may load; Office as the frame of the pane. The pane speaks to this service only.
const POLICY: &str = "default-src 'none'; \
    script-src 'self' https://appsforoffice.microsoft.com https://ajax.aspnetcdn.com; \
    style-src 'self' 'unsafe-inline'; \
    img-src 'self' data:; \
    font-src 'self'; \
    connect-src 'self'; \
    base-uri 'none'; \
    form-action 'none'; \
    frame-ancestors 'self' https://*.office.com https://*.officeapps.live.com";

/// Runs before every route.
pub async fn guard(State(address): State<Address>, request: Request, next: Next) -> Response {
    // Office shows a generic image for an icon sent with `no-store`
    let icon = request.uri().path().trim_start_matches('/').starts_with("word/");
    let mut response = if allowed(&address, request.uri().path(), request.headers()) {
        next.run(request).await
    } else {
        // the body of the request is not read
        crate::service::error(StatusCode::FORBIDDEN, "only the Word pane of Merlit may use this service")
    };
    let headers = [
        (header::CONTENT_SECURITY_POLICY, POLICY),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (HeaderName::from_static("cross-origin-resource-policy"), "same-origin"),
    ];
    for (name, value) in headers {
        response.headers_mut().insert(name, HeaderValue::from_static(value));
    }
    if !icon {
        // the page of the program that runs, also after an update
        response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

fn allowed(address: &Address, path: &str, headers: &HeaderMap) -> bool {
    // None: not given; Some(true): all of its values are accepted ones
    let given = |name: HeaderName, accepted: &[&str]| {
        let mut values = headers.get_all(name).iter().peekable();
        values.peek()?;
        Some(values.all(|v| accepted.iter().any(|a| v.as_bytes().eq_ignore_ascii_case(a.as_bytes()))))
    };
    let site = HeaderName::from_static("sec-fetch-site");
    if given(header::HOST, &[&address.host()]) != Some(true) {
        return false;
    }
    let origin = given(header::ORIGIN, &[&address.origin()]);
    if path.starts_with("/api") {
        let same = given(site, &["same-origin"]);
        origin != Some(false) && same != Some(false) && (origin == Some(true) || same == Some(true))
    } else {
        // `none`: opened by the user or by Word, not by a page
        origin != Some(false) && given(site, &["same-origin", "none"]) != Some(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: (&str, &str) = ("host", "localhost:7879");
    const ORIGIN: (&str, &str) = ("origin", "https://localhost:7879");

    fn asks(path: &str, headers: &[(&str, &str)]) -> bool {
        let mut map = HeaderMap::new();
        for (n, v) in headers {
            map.append(HeaderName::from_bytes(n.as_bytes()).unwrap(), v.parse().unwrap());
        }
        allowed(&Address { port: 7879, ..Address::default() }, path, &map)
    }

    #[test]
    fn the_pane_is_served() {
        for path in ["/word.html", "/assets/word.js"] {
            assert!(asks(path, &[HOST]));
            assert!(asks(path, &[HOST, ("sec-fetch-site", "none")]));
            assert!(asks(path, &[HOST, ORIGIN, ("sec-fetch-site", "same-origin")]));
        }
        assert!(asks("/api/search", &[HOST, ("sec-fetch-site", "same-origin")]));
        assert!(asks("/api/format", &[HOST, ORIGIN, ("sec-fetch-site", "same-origin")]));
        assert!(asks("/api/health", &[HOST, ORIGIN]));
    }

    // scenario: word-citations/Foreign page is refused
    #[test]
    fn another_host_origin_or_site_is_refused_on_every_path() {
        for path in ["/word.html", "/assets/word.js", "/api/search", "/api/format", "/"] {
            assert!(!asks(path, &[ORIGIN]), "no host");
            for host in [
                "evil.example:7879",
                "evil.example",
                "localhost",
                "localhost:7878",
                "127.0.0.1:7879",
                "[::1]:7879",
                "localhost.:7879",
                "",
            ] {
                assert!(!asks(path, &[("host", host), ORIGIN]), "{path} {host}");
            }
            assert!(!asks(path, &[HOST, ("host", "evil.example"), ORIGIN]), "two hosts");
            for origin in [
                "https://evil.example",
                "null",
                "http://localhost:7879",
                "https://localhost:7878",
                "https://localhost",
                "https://localhost:7879.evil.example",
                "",
            ] {
                assert!(!asks(path, &[HOST, ("origin", origin)]), "{path} {origin}");
                assert!(!asks(path, &[HOST, ORIGIN, ("origin", origin)]), "{path} two origins");
            }
            for site in ["cross-site", "same-site", ""] {
                assert!(!asks(path, &[HOST, ("sec-fetch-site", site)]), "{path} {site}");
                assert!(!asks(path, &[HOST, ORIGIN, ("sec-fetch-site", site)]), "{path} {site}");
            }
        }
    }

    #[test]
    fn the_api_needs_a_proof() {
        for path in ["/api/health", "/api/search", "/api/nothing"] {
            assert!(!asks(path, &[HOST]), "{path}");
            assert!(!asks(path, &[HOST, ("sec-fetch-site", "none")]), "{path}");
        }
    }
}
