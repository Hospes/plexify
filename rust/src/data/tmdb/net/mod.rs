//! The real [`Transport`]: HTTPS to TMDB (rust/MIGRATION.md, Phase 3). The certificates are Kotlin's: Kotlin uses
//! Ktor's curl engine, with Schannel on Windows and OpenSSL with the CA bundle Plexify picks on Linux.
//!
//! - Windows: libcurl with Schannel too ([`windows`]), so the Windows certificate store and Schannel's revocation
//!   check of the whole chain apply as in Kotlin.
//! - Linux: ureq with rustls ([`linux`]), trusting only the CA bundle Kotlin picks ([`ca_bundle`]), with no
//!   revocation check, as curl with OpenSSL does by default.
//!
//! Below that, each client works its own way: redirects, proxies from the environment, compression, and errors
//! (rust/MIGRATION.md, accepted differences).

use super::http::Transport;

#[cfg(not(windows))]
mod linux;
#[cfg(windows)]
mod windows;

/// Sent with every request.
pub const USER_AGENT: &str = concat!("plexify/", env!("PLEXIFY_VERSION"));

/// Redirects a request follows before it fails.
pub const MAX_REDIRECTS: u32 = 10;

/// The transport of this platform.
pub fn system_transport() -> Box<dyn Transport> {
    #[cfg(windows)]
    return Box::new(windows::CurlTransport::new());
    #[cfg(not(windows))]
    return Box::new(linux::UreqTransport::new());
}

/// The CA bundle Kotlin hands curl on Linux: `SSL_CERT_FILE`, else `CURL_CA_BUNDLE` (the first that isn't blank),
/// else the first of the distro paths that exists. `None` when there is none.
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

/// The proxy for an HTTPS request to [host], from the environment as curl reads it: `https_proxy`, else `all_proxy`,
/// each in lower case first and an empty one skipped, unless `no_proxy` names the host. `http_proxy` is for `http://`
/// addresses, so it doesn't count: systems that set only that one reach TMDB directly. With the variable's name, for
/// an error that mustn't show the value, which may hold a password.
pub fn https_proxy(
    host: &str,
    env: impl Fn(&str) -> Option<String>,
) -> Option<(&'static str, String)> {
    let set = |name: &str| env(name).filter(|value| !value.is_empty());
    let (name, proxy) = ["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY"]
        .into_iter()
        .find_map(|name| Some((name, set(name)?)))?;
    let exempt = set("no_proxy")
        .or_else(|| set("NO_PROXY"))
        .is_some_and(|list| is_exempt(host, &list));
    (!exempt).then_some((name, proxy))
}

/// Whether a `no_proxy` [list] covers [host]: `*`, or a domain [host] is or is under, with or without a leading dot.
/// Commas and spaces separate the entries.
fn is_exempt(host: &str, list: &str) -> bool {
    let host = host.to_ascii_lowercase();
    list.split([',', ' ', '\t']).any(|entry| {
        let entry = entry.trim_end_matches('.').to_ascii_lowercase();
        let domain = entry.strip_prefix('.').unwrap_or(&entry);
        entry == "*"
            || host == domain
            || (!domain.is_empty() && host.ends_with(&format!(".{domain}")))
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
    fn the_proxy_is_the_one_for_https_and_http_proxy_does_not_count() {
        let proxy = |pairs: &[(&str, &str)]| https_proxy("api.themoviedb.org", env(pairs));
        let some = |name, value: &str| Some((name, value.to_string()));

        assert_eq!(proxy(&[]), None);
        assert_eq!(proxy(&[("http_proxy", "h:1"), ("HTTP_PROXY", "h:2")]), None);
        assert_eq!(
            proxy(&[("ALL_PROXY", "a:1"), ("HTTPS_PROXY", "s:1")]),
            some("HTTPS_PROXY", "s:1")
        );
        assert_eq!(
            proxy(&[("HTTPS_PROXY", "s:1"), ("https_proxy", "s:2")]),
            some("https_proxy", "s:2")
        );
        assert_eq!(
            proxy(&[("https_proxy", ""), ("all_proxy", "a:1")]),
            some("all_proxy", "a:1")
        );
    }

    #[test]
    fn no_proxy_exempts_a_host_and_the_domains_it_is_under() {
        let used = |name: &str, list: &str| {
            https_proxy(
                "api.themoviedb.org",
                env(&[("https_proxy", "p:1"), (name, list)]),
            )
            .is_some()
        };
        for list in [
            "api.themoviedb.org",
            "themoviedb.org",
            ".themoviedb.org",
            "TheMovieDB.org.",
            "localhost, api.themoviedb.org",
            "localhost themoviedb.org",
            "*",
        ] {
            assert!(!used("no_proxy", list), "{list}");
            assert!(!used("NO_PROXY", list), "{list}");
        }
        for list in [
            "",
            ",",
            ".",
            "moviedb.org",
            "www.themoviedb.org",
            "localhost",
        ] {
            assert!(used("no_proxy", list), "{list}");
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
}
