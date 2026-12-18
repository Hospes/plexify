//! ureq with rustls on Linux. Kotlin's curl there uses OpenSSL with one CA file, the bundle Plexify picks, and no
//! revocation check (curl's default); this transport trusts the same file and checks no revocation either. The proxy
//! is the one curl would pick from the environment.
//!
//! curl's connect timeout covers the name lookup, the connection and the TLS handshake in one budget; ureq times the
//! lookup apart, so each gets the connect timeout.

use std::sync::{Arc, OnceLock};

use rustls_pki_types::CertificateDer;
use rustls_pki_types::pem::PemObject;
use ureq::config::Config;
use ureq::tls::{Certificate, RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, Proxy};

use super::{ACCEPT, HOST, MAX_REDIRECTS, OTHER_HEADERS, USER_AGENT, ca_bundle, proxy_for};
use crate::data::tmdb::http::{HttpRequest, HttpResponse, Transport, TransportError};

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

fn agent() -> Result<Agent, String> {
    let proxy = match proxy_for(HOST, env) {
        Some(proxy) => {
            Some(Proxy::new(&proxy).map_err(|error| format!("bad proxy '{proxy}': {error}"))?)
        }
        None => None,
    };
    #[allow(deprecated)] // ring has no post-quantum key exchange yet; TMDB doesn't need one
    let crypto = Arc::new(rustls::crypto::ring::default_provider());
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::Specific(Arc::new(root_certs()?)))
        .unversioned_rustls_crypto_provider(crypto)
        .build();
    let config = Config::builder()
        .http_status_as_error(false)
        .proxy(proxy)
        .tls_config(tls)
        .max_redirects(MAX_REDIRECTS)
        .user_agent(USER_AGENT)
        .accept(ACCEPT)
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
        for (name, value) in OTHER_HEADERS {
            call = call.header(name, value);
        }
        if let Some(token) = &request.bearer {
            call = call.header("Authorization", format!("Bearer {token}"));
        }
        let mut response = call.call().map_err(no_answer)?;
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned())
        };
        let (content_type, retry_after) = (header("Content-Type"), header("Retry-After"));
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .with_config()
            .limit(u64::MAX)
            .read_to_vec()
            .map_err(no_answer)?;
        Ok(HttpResponse {
            status,
            content_type,
            retry_after,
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
