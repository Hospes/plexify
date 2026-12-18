//! libcurl with Schannel, as Ktor's curl engine runs it on Windows: no CA file, so Schannel verifies against the
//! Windows certificate store and checks the revocation of the whole chain, failing when it can't be checked.

use std::cell::RefCell;

use curl::easy::{Easy, List};

use super::{ACCEPT, OTHER_HEADERS, USER_AGENT, proxy_for};
use crate::data::tmdb::http::{HttpRequest, HttpResponse, Transport, TransportError};

pub struct CurlTransport {
    /// One handle for the run, so its connection is reused, as Ktor's engine reuses its connections.
    easy: RefCell<Easy>,
}

impl CurlTransport {
    pub fn new() -> CurlTransport {
        CurlTransport {
            easy: RefCell::new(Easy::new()),
        }
    }
}

/// What a transfer got before it ended.
#[derive(Default)]
struct Received {
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Transport for CurlTransport {
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        let mut easy = self.easy.borrow_mut();
        easy.reset();
        let mut received = Received::default();
        let result = perform(&mut easy, request, &mut received);
        let status = easy.response_code().unwrap_or(0);
        match result {
            Ok(()) => {}
            Err(error) if error.is_operation_timedout() => return Err(TransportError::Timeout),
            // Once a status has arrived, Ktor's engine takes the transfer as answered, with the body it got.
            Err(_) if status != 0 => {}
            Err(error) => return Err(TransportError::Failed(reason(&error))),
        }
        Ok(HttpResponse {
            status: u16::try_from(status).unwrap_or(0),
            headers: received.headers,
            body: received.body,
        })
    }
}

/// curl's message for [error]: its description and its code.
fn reason(error: &curl::Error) -> String {
    format!("{} (CURLcode {})", error.description(), error.code())
}

fn perform(
    easy: &mut Easy,
    request: &HttpRequest,
    received: &mut Received,
) -> Result<(), curl::Error> {
    easy.url(&request.url())?;
    easy.get(true)?;
    let mut headers = List::new();
    let standard = [("Accept", ACCEPT), ("User-Agent", USER_AGENT)];
    for (name, value) in standard.into_iter().chain(OTHER_HEADERS) {
        headers.append(&format!("{name}: {value}"))?;
    }
    if let Some(token) = &request.bearer {
        headers.append(&format!("Authorization: Bearer {token}"))?;
    }
    easy.http_headers(headers)?;
    // Every encoding this libcurl can decode, as Ktor asks for.
    easy.accept_encoding("")?;
    // The proxy Kotlin's curl picks; an empty one turns curl's own lookup off.
    let proxy = proxy_for(&request.target.host, |name| {
        std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
    });
    easy.proxy(proxy.as_deref().unwrap_or(""))?;
    easy.connect_timeout(request.connect_timeout)?;
    easy.timeout(request.request_timeout)?;

    let mut transfer = easy.transfer();
    transfer.write_function(|data| {
        received.body.extend_from_slice(data);
        Ok(data.len())
    })?;
    transfer.header_function(|line| {
        let line = String::from_utf8_lossy(line);
        // A new status line starts the headers of the next response, a proxy's CONNECT answer before TMDB's.
        if line.starts_with("HTTP/") {
            received.headers.clear();
        } else if let Some((name, value)) = line.split_once(':') {
            received
                .headers
                .push((name.trim().to_string(), value.trim().to_string()));
        }
        true
    })?;
    transfer.perform()
}
