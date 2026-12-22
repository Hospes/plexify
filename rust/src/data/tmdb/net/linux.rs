//! ureq with rustls on Linux. Kotlin's curl there uses OpenSSL with one CA file, the bundle Plexify picks, and no
//! revocation check (curl's default); this transport trusts the same file and checks no revocation either. The proxy
//! is the one curl would take ([`https_proxy`]): ureq's own choice also takes `http_proxy`, and prefers `ALL_PROXY`.
//!
//! curl's connect timeout covers the name lookup, the connection and the TLS handshake in one budget; ureq times the
//! lookup apart, so each gets the connect timeout.

use std::sync::{Arc, OnceLock};

use rustls_pki_types::CertificateDer;
use rustls_pki_types::pem::PemObject;
use ureq::config::{Config, RedirectAuthHeaders};
use ureq::tls::{Certificate, RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, Proxy};

use super::{MAX_REDIRECTS, USER_AGENT, ca_bundle, https_proxy};
use crate::data::tmdb::http::{HttpRequest, HttpResponse, Transport, TransportError};

/// The host of every request, but for the tests'.
const TMDB_HOST: &str = "api.themoviedb.org";

pub struct UreqTransport {
    /// Built at the first request: the certificates are read then, as curl reads its CA file.
    agent: OnceLock<Result<Agent, String>>,
}

impl UreqTransport {
    pub fn new() -> UreqTransport {
        UreqTransport {
            agent: OnceLock::new(),
        }
    }
}

fn env(name: &str) -> Option<String> {
    std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
}

/// The roots of the CA bundle Kotlin would pick: none when there is no bundle, so every request fails verification,
/// as curl's would.
fn root_certs() -> Result<Vec<Certificate<'static>>, String> {
    let Some(path) = ca_bundle(env, |path| std::path::Path::new(path).exists()) else {
        return Ok(Vec::new());
    };
    let certificates = CertificateDer::pem_file_iter(&path)
        .and_then(|certificates| certificates.collect::<Result<Vec<_>, _>>())
        .map_err(|error| format!("error setting certificate file: {path} ({error})"))?;
    Ok(certificates
        .into_iter()
        .map(|der| Certificate::from_der(der.as_ref()).to_owned())
        .collect())
}

/// The proxy to reach TMDB through. One that can't be used fails every request instead of being passed over: the user
/// asked for it, and going around it may show TMDB's name to a network it was meant to be kept from.
fn proxy() -> Result<Option<Proxy>, String> {
    let Some((name, value)) = https_proxy(TMDB_HOST, env) else {
        return Ok(None);
    };
    Proxy::new(&value)
        .map(Some)
        .map_err(|_| format!("{name} doesn't name a proxy Plexify can use"))
}

fn agent() -> Result<Agent, String> {
    #[allow(deprecated)] // ring has no post-quantum key exchange yet; TMDB doesn't need one
    let crypto = Arc::new(rustls::crypto::ring::default_provider());
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::Specific(Arc::new(root_certs()?)))
        .unversioned_rustls_crypto_provider(crypto)
        .build();
    let config = Config::builder()
        .http_status_as_error(false)
        .proxy(proxy()?)
        .tls_config(tls)
        .max_redirects(MAX_REDIRECTS)
        .redirect_auth_headers(RedirectAuthHeaders::SameHost)
        .user_agent(USER_AGENT)
        .accept("application/json")
        .build();
    Ok(config.new_agent())
}

impl Transport for UreqTransport {
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        let agent = self
            .agent
            .get_or_init(agent)
            .as_ref()
            .map_err(|error| TransportError::Failed(error.clone()))?;
        let mut call = agent
            .get(&request.url())
            .config()
            .timeout_resolve(Some(request.connect_timeout))
            .timeout_connect(Some(request.connect_timeout))
            .timeout_global(Some(request.request_timeout))
            .build();
        if let Some(token) = &request.bearer {
            call = call.header("Authorization", format!("Bearer {token}"));
        }
        let mut response = call.call().map_err(no_answer)?;
        let headers = response
            .headers()
            .iter()
            .map(|(name, value)| {
                (
                    name.as_str().to_string(),
                    String::from_utf8_lossy(value.as_bytes()).into_owned(),
                )
            })
            .collect();
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .with_config()
            .limit(u64::MAX)
            .read_to_vec()
            .map_err(no_answer)?;
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

fn no_answer(error: ureq::Error) -> TransportError {
    match &error {
        ureq::Error::Timeout(_) => TransportError::Timeout,
        ureq::Error::Io(io) if io.kind() == std::io::ErrorKind::TimedOut => TransportError::Timeout,
        _ => TransportError::Failed(error.to_string()),
    }
}
