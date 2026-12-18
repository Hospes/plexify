//! ureq with rustls on Linux. Kotlin's curl there uses OpenSSL with one CA file, the bundle Plexify picks, and no
//! revocation check (curl's default); this transport trusts the same file and checks no revocation either.
//!
//! curl's connect timeout covers the name lookup, the connection and the TLS handshake in one budget; ureq times the
//! lookup apart, so each gets the connect timeout.

use std::io::Read;
use std::sync::{Arc, OnceLock};

use rustls_pki_types::CertificateDer;
use rustls_pki_types::pem::PemObject;
use ureq::config::Config;
use ureq::tls::{Certificate, RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, Proxy};

use super::{ACCEPT, OTHER_HEADERS, USER_AGENT, ca_bundle, proxy_for};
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
    #[allow(deprecated)] // ring has no post-quantum key exchange yet; TMDB doesn't need one
    let crypto = Arc::new(rustls::crypto::ring::default_provider());
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::Specific(Arc::new(root_certs()?)))
        .unversioned_rustls_crypto_provider(crypto)
        .build();
    let config = Config::builder()
        .http_status_as_error(false)
        .proxy(None)
        .tls_config(tls)
        // TmdbHttp follows redirects, as Ktor does.
        .max_redirects(0)
        .max_redirects_will_error(false)
        .user_agent(USER_AGENT)
        .accept(ACCEPT)
        .build();
    Ok(config.new_agent())
}

/// The proxy Kotlin's curl picks for [host]. Its URL may hold a password, so the error doesn't print it.
fn proxy(host: &str) -> Result<Option<Proxy>, TransportError> {
    proxy_for(host, env)
        .map(|proxy| {
            Proxy::new(&proxy)
                .map_err(|_| TransportError::Failed("Couldn't resolve proxy name".to_string()))
        })
        .transpose()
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
            .proxy(proxy(&request.target.host)?)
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
        let mut body = Vec::new();
        let mut reader = response.body_mut().with_config().limit(u64::MAX).reader();
        let mut chunk = [0u8; 16 * 1024];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => body.extend_from_slice(&chunk[..read]),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(error) if is_timeout(&error) => return Err(TransportError::Timeout),
                // Once a status has arrived, Ktor's curl engine takes the transfer as answered, with the body it got.
                Err(_) => break,
            }
        }
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

fn is_timeout(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::TimedOut
        || error
            .get_ref()
            .and_then(|inner| inner.downcast_ref::<ureq::Error>())
            .is_some_and(|inner| matches!(inner, ureq::Error::Timeout(_)))
}

fn no_answer(error: ureq::Error) -> TransportError {
    match &error {
        ureq::Error::Timeout(_) => TransportError::Timeout,
        ureq::Error::Io(io) if io.kind() == std::io::ErrorKind::TimedOut => TransportError::Timeout,
        _ => TransportError::Failed(error.to_string()),
    }
}
