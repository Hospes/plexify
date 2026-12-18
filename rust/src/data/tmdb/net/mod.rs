//! The real [`Transport`]: HTTPS to TMDB as the Kotlin binary sends it (rust/MIGRATION.md, Phase 3). Kotlin uses
//! Ktor's curl engine: libcurl with Schannel on Windows, with OpenSSL and the CA bundle Plexify picks on Linux.
//!
//! - Windows: libcurl with Schannel too ([`windows`]), so the Windows certificate store and Schannel's revocation
//!   check of the whole chain apply as in Kotlin.
//! - Linux: ureq with rustls ([`linux`]), trusting only the CA bundle Kotlin picks ([`ca_bundle`]), with no
//!   revocation check, as curl with OpenSSL does by default.
//!
//! Both send the headers Ktor sends and use the proxy Kotlin's curl (8.20) picks ([`proxy_for`]). Neither follows
//! redirects: `TmdbHttp` does, as Ktor's `HttpRedirect` does. When the transfer breaks off after the status arrived
//! (a body cut short), both hand over the part that came, as Ktor's curl engine does; `TmdbHttp` then checks its
//! `Content-Length`.

use super::http::Transport;

#[cfg(not(windows))]
mod linux;
#[cfg(windows)]
mod windows;

/// The host every request goes to.
pub const HOST: &str = "api.themoviedb.org";

/// Ktor's default `User-Agent`.
pub const USER_AGENT: &str = "ktor-client";
/// Content negotiation's `Accept`.
pub const ACCEPT: &str = "application/json";
/// Ktor's other request headers besides `Authorization`: `HttpPlainText`'s `Accept-Charset`, and the `Content-Type`
/// Plexify's default request sets.
pub const OTHER_HEADERS: [(&str, &str); 2] = [
    ("Accept-Charset", "UTF-8"),
    ("Content-Type", "application/json"),
];

/// The transport of this platform.
pub fn system_transport() -> Box<dyn Transport> {
    #[cfg(windows)]
    return Box::new(windows::CurlTransport::new());
    #[cfg(not(windows))]
    return Box::new(linux::UreqTransport::new());
}

/// The CA bundle Kotlin hands curl on Linux: `SSL_CERT_FILE`, else `CURL_CA_BUNDLE` (the first that isn't blank),
/// else the first of the distro paths that exists. Ktor's libcurl only knows Debian's path, so on Fedora, RHEL or
/// openSUSE every request would fail verification without it. `None` keeps curl's default, which then doesn't exist.
pub fn ca_bundle(
    env: impl Fn(&str) -> Option<String>,
    exists: impl Fn(&str) -> bool,
) -> Option<String> {
    ["SSL_CERT_FILE", "CURL_CA_BUNDLE"]
        .into_iter()
        .filter_map(&env)
        .find(|value| !crate::kotlin::text::trim(value).is_empty())
        .or_else(|| {
            CA_BUNDLE_PATHS
                .into_iter()
                .find(|path| exists(path))
                .map(str::to_string)
        })
}

/// The same list Go's crypto/x509 probes.
const CA_BUNDLE_PATHS: [&str; 6] = [
    "/etc/ssl/certs/ca-certificates.crt", // Debian, Ubuntu, Arch, Gentoo
    "/etc/pki/tls/certs/ca-bundle.crt",   // Fedora, RHEL 6
    "/etc/ssl/ca-bundle.pem",             // openSUSE
    "/etc/pki/tls/cacert.pem",            // OpenELEC
    "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem", // CentOS, RHEL 7
    "/etc/ssl/cert.pem",                  // Alpine
];

/// The proxy curl uses for an https URL to [host], from the environment: none when `no_proxy` (or `NO_PROXY`)
/// names the host; else `https_proxy`, `HTTPS_PROXY`, `all_proxy`, `ALL_PROXY`, the first that is set (curl's
/// `proxy_detect_proxy`). An empty value is no proxy. A proxy without a port gets the one curl 8.20 gives it
/// ([`with_default_port`]).
pub fn proxy_for(host: &str, env: impl Fn(&str) -> Option<String>) -> Option<String> {
    let no_proxy = env("no_proxy").or_else(|| env("NO_PROXY"));
    if no_proxy.is_some_and(|list| no_proxy_matches(host, &list)) {
        return None;
    }
    ["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY"]
        .into_iter()
        .find_map(env)
        .filter(|proxy| !proxy.is_empty())
        .map(|proxy| with_default_port(&proxy))
}

/// [proxy] with a port: curl 8.20, the version inside Kotlin's Ktor, gives a proxy without one 443 for `https://` and
/// 1080 for anything else (`http://`, SOCKS, or no scheme). Newer curl and ureq would take the scheme's own port.
pub fn with_default_port(proxy: &str) -> String {
    let (scheme, rest) = match proxy.split_once("://") {
        Some((scheme, rest)) => (Some(scheme), rest),
        None => (None, proxy),
    };
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(authority_end);
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let has_port = match host.rfind(']') {
        Some(bracket) => host[bracket + 1..].starts_with(':'),
        None => host.contains(':'),
    };
    if has_port {
        return proxy.to_string();
    }
    let port = if scheme.is_some_and(|scheme| scheme.eq_ignore_ascii_case("https")) {
        443
    } else {
        1080
    };
    let scheme = scheme
        .map(|scheme| format!("{scheme}://"))
        .unwrap_or_default();
    format!("{scheme}{authority}:{port}{tail}")
}

/// Whether curl's `no_proxy` list names [host] (curl's `proxy_check_noproxy` for a host name): `*` alone names every
/// host; otherwise each entry names a host and its subdomains, a leading or trailing dot aside, case aside. Entries
/// are separated by commas, with blanks around them; an entry followed by anything but a comma ends the list.
pub fn no_proxy_matches(host: &str, list: &str) -> bool {
    if list.is_empty() {
        return false;
    }
    if list == "*" {
        return true;
    }
    let host = host.strip_suffix('.').unwrap_or(host);
    let is_blank = |c: char| c == ' ' || c == '\t';
    let mut rest = list;
    while !rest.is_empty() {
        rest = rest.trim_start_matches(is_blank);
        let end = rest
            .find(|c: char| is_blank(c) || c == ',')
            .unwrap_or(rest.len());
        let (entry, after) = rest.split_at(end);
        if !entry.is_empty() && host_matches(host, entry) {
            return true;
        }
        rest = after.trim_start_matches(is_blank);
        if !rest.starts_with(',') {
            break;
        }
        rest = rest.trim_start_matches(',');
    }
    false
}

/// curl's `match_host`: [entry] names [host] or a domain above it.
fn host_matches(host: &str, entry: &str) -> bool {
    let entry = entry.strip_suffix('.').unwrap_or(entry);
    let entry = entry.strip_prefix('.').unwrap_or(entry);
    if entry.len() == host.len() {
        entry.eq_ignore_ascii_case(host)
    } else if entry.len() < host.len() {
        let tail = host.len() - entry.len();
        host.as_bytes()[tail - 1] == b'.'
            && host.as_bytes()[tail..].eq_ignore_ascii_case(entry.as_bytes())
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
        }
    }

    #[test]
    fn the_ca_bundle_comes_from_the_environment_then_the_distro_paths() {
        let none = |_: &str| false;
        assert_eq!(
            ca_bundle(
                env(&[("SSL_CERT_FILE", " "), ("CURL_CA_BUNDLE", "/curl.pem")]),
                none
            ),
            Some("/curl.pem".to_string())
        );
        assert_eq!(
            ca_bundle(
                env(&[
                    ("SSL_CERT_FILE", "/ssl.pem"),
                    ("CURL_CA_BUNDLE", "/curl.pem")
                ]),
                none
            ),
            Some("/ssl.pem".to_string())
        );
        // U+001C is blank to Kotlin.
        assert_eq!(ca_bundle(env(&[("SSL_CERT_FILE", "\u{1C}")]), none), None);
        let fedora =
            |path: &str| path == "/etc/pki/tls/certs/ca-bundle.crt" || path == "/etc/ssl/cert.pem";
        assert_eq!(
            ca_bundle(env(&[]), fedora),
            Some("/etc/pki/tls/certs/ca-bundle.crt".to_string())
        );
    }

    #[test]
    fn the_proxy_is_picked_as_curl_picks_it() {
        assert_eq!(
            proxy_for(
                HOST,
                env(&[
                    ("HTTPS_PROXY", "http://upper:1"),
                    ("https_proxy", "http://lower:1")
                ])
            ),
            Some("http://lower:1".to_string())
        );
        assert_eq!(
            proxy_for(
                HOST,
                env(&[
                    ("ALL_PROXY", "socks5://all:1"),
                    ("HTTPS_PROXY", "http://https:1")
                ])
            ),
            Some("http://https:1".to_string())
        );
        assert_eq!(
            proxy_for(HOST, env(&[("all_proxy", "p:1")])),
            Some("p:1".to_string())
        );
        // HTTP_PROXY is for http URLs only; a set but empty variable is no proxy.
        assert_eq!(
            proxy_for(HOST, env(&[("HTTP_PROXY", "p:1"), ("http_proxy", "p:1")])),
            None
        );
        assert_eq!(
            proxy_for(HOST, env(&[("https_proxy", ""), ("all_proxy", "p:1")])),
            None
        );
        assert_eq!(
            proxy_for(
                HOST,
                env(&[("https_proxy", "p:1"), ("NO_PROXY", "themoviedb.org")])
            ),
            None
        );
        assert_eq!(
            proxy_for(
                HOST,
                env(&[("https_proxy", "p:1"), ("no_proxy", ""), ("NO_PROXY", "*")])
            ),
            Some("p:1".to_string()),
            "a set no_proxy hides NO_PROXY"
        );
    }

    #[test]
    fn a_proxy_without_a_port_gets_curl_8_20s() {
        assert_eq!(with_default_port("http://proxy"), "http://proxy:1080");
        assert_eq!(with_default_port("proxy"), "proxy:1080");
        assert_eq!(
            with_default_port("HTTPS://user:pw@proxy/"),
            "HTTPS://user:pw@proxy:443/"
        );
        assert_eq!(with_default_port("socks5://[::1]"), "socks5://[::1]:1080");
        assert_eq!(
            with_default_port("socks5://[::1]:9050"),
            "socks5://[::1]:9050"
        );
        assert_eq!(with_default_port("http://proxy:3128"), "http://proxy:3128");
        assert_eq!(
            proxy_for(HOST, env(&[("https_proxy", "p")])),
            Some("p:1080".to_string())
        );
    }

    #[test]
    fn no_proxy_names_hosts_and_their_subdomains() {
        assert!(no_proxy_matches(HOST, "*"));
        assert!(no_proxy_matches(HOST, "example.com, .TheMovieDB.org."));
        assert!(no_proxy_matches(HOST, "api.themoviedb.org"));
        assert!(no_proxy_matches(
            HOST,
            ",, localhost\t,\tapi.themoviedb.org"
        ));
        assert!(
            !no_proxy_matches(HOST, "localhost api.themoviedb.org"),
            "a blank without a comma ends the list"
        );
        assert!(!no_proxy_matches(HOST, "moviedb.org"));
        assert!(!no_proxy_matches(HOST, "*.themoviedb.org"));
        assert!(!no_proxy_matches(HOST, "*, localhost"));
        assert!(!no_proxy_matches(HOST, "sub.api.themoviedb.org"));
        assert!(!no_proxy_matches(HOST, ""));
    }
}
