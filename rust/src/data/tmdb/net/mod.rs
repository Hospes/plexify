//! The real [`Transport`]: HTTPS to TMDB (rust/MIGRATION.md, Phase 3). The certificates are Kotlin's: Kotlin uses
//! Ktor's curl engine, with Schannel on Windows and OpenSSL with the CA bundle Plexify picks on Linux.
//!
//! - Windows: libcurl with Schannel too ([`windows`]), so the Windows certificate store and Schannel's revocation
//!   check of the whole chain apply as in Kotlin.
//! - Linux: ureq with rustls ([`linux`]), trusting only the CA bundle Kotlin picks ([`ca_bundle`]), with no
//!   revocation check, as curl with OpenSSL does by default.
//!
//! Both take the same proxy from the environment (on Linux through [`proxy`], as ureq's own choice differs). Below that,
//! each client works its own way: redirects, compression, and errors (rust/MIGRATION.md, accepted differences).

use super::http::Transport;

#[cfg(not(windows))]
mod linux;
#[cfg(not(windows))]
mod proxy;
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
