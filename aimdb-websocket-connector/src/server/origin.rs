//! Which websites may connect.
//!
//! Browsers let any website open a WebSocket to any server the browser can
//! reach, including one on `localhost`, and leave it to the server to check
//! where the connection comes from (cross-site WebSocket hijacking, CWE-1385).
//! They report it in the `Origin` header, which a page cannot change.

use axum::http::{header, HeaderMap};

/// The websites whose pages may connect, besides those from this server.
#[derive(Clone, Debug)]
pub(crate) enum OriginPolicy {
    /// Pages from this server and from the listed origins, in lower case.
    Listed(Vec<String>),
    /// Pages from anywhere.
    Any,
}

impl Default for OriginPolicy {
    fn default() -> Self {
        Self::Listed(Vec::new())
    }
}

impl OriginPolicy {
    /// Checks an upgrade request. `loopback` tells whether the server is bound
    /// to a loopback address.
    ///
    /// A client without an `Origin` is not a browser and is let through: it
    /// could send any value it likes.
    pub(crate) fn allows(&self, headers: &HeaderMap, loopback: bool) -> bool {
        let Self::Listed(listed) = self else {
            return true;
        };
        let mut origins = headers.get_all(header::ORIGIN).iter();
        let Some(origin) = origins.next() else {
            return true;
        };
        let (Ok(origin), None) = (origin.to_str(), origins.next()) else {
            return false;
        };
        let origin = origin.to_ascii_lowercase();
        listed.contains(&origin) || is_same_site(&origin, headers, loopback)
    }
}

/// Brings an origin into the form browsers send: `scheme://host[:port]` in
/// lower case, without a path. `None` if it is not an origin.
pub(crate) fn normalize(origin: &str) -> Option<String> {
    let origin = origin.trim_end_matches('/').to_ascii_lowercase();
    let (scheme, authority) = origin.split_once("://")?;
    let is_authority = !authority.is_empty()
        && !authority.contains(|c: char| {
            matches!(c, '/' | '?' | '#' | '@' | '*' | ',') || c.is_whitespace()
        });
    if scheme.is_empty() || !is_authority {
        return None;
    }
    // Browsers leave out the default port.
    let default_port = match scheme {
        "http" => ":80",
        "https" => ":443",
        _ => return Some(origin),
    };
    Some(match origin.strip_suffix(default_port) {
        Some(short) => short.to_string(),
        None => origin,
    })
}

/// Whether the page came from the address the request went to.
fn is_same_site(origin: &str, headers: &HeaderMap, loopback: bool) -> bool {
    let Some(host) = headers
        .get(header::HOST)
        .and_then(|host| host.to_str().ok())
    else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    let Some((_, authority)) = origin.split_once("://") else {
        return false; // "null", for example from a sandboxed frame or a file
    };
    // DNS rebinding: a website can point its own name at this computer, and
    // then both headers carry that name. Nobody else can use the local names.
    authority == host && (!loopback || is_local_name(&host))
}

/// `localhost`, a name below it, or a loopback address, each with or without a
/// port. `host` is in lower case.
fn is_local_name(host: &str) -> bool {
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) && !name.ends_with(':') => {
            name
        }
        _ => host,
    };
    if name == "localhost" || name.ends_with(".localhost") {
        return true;
    }
    let address = name
        .strip_prefix('[')
        .and_then(|name| name.strip_suffix(']'))
        .unwrap_or(name);
    address
        .parse::<core::net::IpAddr>()
        .is_ok_and(|address| address.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(host: &str, origins: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, host.parse().unwrap());
        for origin in origins {
            headers.append(header::ORIGIN, origin.parse().unwrap());
        }
        headers
    }

    #[test]
    fn a_client_that_is_no_browser_is_allowed() {
        let policy = OriginPolicy::default();
        assert!(policy.allows(&headers("hub.example", &[]), false));
        assert!(policy.allows(&headers("127.0.0.1:8080", &[]), true));
        assert!(policy.allows(&HeaderMap::new(), true));
    }

    #[test]
    fn only_pages_from_this_server_are_allowed_by_default() {
        let policy = OriginPolicy::default();
        for (host, origin, expected) in [
            ("hub.example", "https://hub.example", true),
            ("Hub.Example", "https://hub.example", true),
            ("192.168.0.5:8080", "http://192.168.0.5:8080", true),
            ("hub.example", "https://attacker.example", false),
            ("hub.example", "https://hub.example.attacker.example", false),
            ("hub.example:8080", "https://hub.example:3000", false),
            ("hub.example", "null", false),
            ("hub.example", "", false),
        ] {
            let allowed = policy.allows(&headers(host, &[origin]), false);
            assert_eq!(allowed, expected, "{origin} to {host}");
        }
    }

    #[test]
    fn a_loopback_server_also_needs_a_local_name() {
        let policy = OriginPolicy::default();
        for (host, expected) in [
            ("localhost:8080", true),
            ("localhost", true),
            ("app.localhost:8080", true),
            ("127.0.0.1:8080", true),
            ("[::1]:8080", true),
            ("[::1]", true),
            ("attacker.example:8080", false),
            ("localhost.attacker.example", false),
            ("192.168.0.5:8080", false),
        ] {
            let request = headers(host, &[&format!("http://{host}")]);
            assert_eq!(policy.allows(&request, true), expected, "{host}");
            assert!(policy.allows(&request, false), "{host}");
        }
    }

    #[test]
    fn listed_origins_are_allowed_from_anywhere() {
        let listed = normalize("https://App.Example/").unwrap();
        let policy = OriginPolicy::Listed(vec![listed]);
        // As behind a proxy on the same machine, with and without its `Host`.
        for host in ["127.0.0.1:8080", "app.example"] {
            assert!(policy.allows(&headers(host, &["https://app.example"]), true));
            assert!(!policy.allows(&headers(host, &["http://app.example:81"]), true));
        }
    }

    #[test]
    fn ambiguous_origins_are_refused() {
        let policy = OriginPolicy::default();
        let two = ["https://hub.example", "https://attacker.example"];
        assert!(!policy.allows(&headers("hub.example", &two), false));
        let mut unreadable = headers("hub.example", &[]);
        let value = axum::http::HeaderValue::from_bytes(b"https://\xff").unwrap();
        unreadable.insert(header::ORIGIN, value);
        assert!(!policy.allows(&unreadable, false));
    }

    #[test]
    fn any_origin_has_to_be_asked_for() {
        let request = headers("hub.example", &["https://elsewhere.example"]);
        assert!(OriginPolicy::Any.allows(&request, true));
    }

    #[test]
    fn origins_are_brought_into_the_form_browsers_send() {
        for (given, expected) in [
            ("https://app.example", Some("https://app.example")),
            ("HTTPS://App.Example:443/", Some("https://app.example")),
            ("http://app.example:80", Some("http://app.example")),
            ("http://app.example:443", Some("http://app.example:443")),
            ("http://[::1]:3000", Some("http://[::1]:3000")),
            ("app.example", None),
            ("https://", None),
            ("https://app.example/page", None),
            ("https://*.example", None),
            ("*", None),
            ("null", None),
        ] {
            assert_eq!(normalize(given).as_deref(), expected, "{given}");
        }
    }
}
