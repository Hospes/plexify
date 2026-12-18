//! libcurl with Schannel, as Ktor's curl engine runs it on Windows: no CA file, so Schannel verifies against the
//! Windows certificate store and checks the revocation of the whole chain, failing when it can't be checked. curl
//! reads the proxy variables itself.

use std::cell::RefCell;

use curl::easy::{Easy, List};

use super::{ACCEPT, MAX_REDIRECTS, OTHER_HEADERS, USER_AGENT};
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

impl Transport for CurlTransport {
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        let mut easy = self.easy.borrow_mut();
        easy.reset();
        perform(&mut easy, request).map_err(|error| {
            if error.is_operation_timedout() {
                TransportError::Timeout
            } else {
                TransportError::Failed(reason(&error))
            }
        })
    }
}

/// curl's message for [error], as Ktor's engine gives it: its description and its code.
fn reason(error: &curl::Error) -> String {
    format!("{} (CURLcode {})", error.description(), error.code())
}

fn perform(easy: &mut Easy, request: &HttpRequest) -> Result<HttpResponse, curl::Error> {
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
    easy.follow_location(true)?;
    easy.max_redirections(MAX_REDIRECTS)?;
    easy.connect_timeout(request.connect_timeout)?;
    easy.timeout(request.request_timeout)?;

    let mut body = Vec::new();
    let mut header_lines: Vec<String> = Vec::new();
    {
        let mut transfer = easy.transfer();
        transfer.write_function(|data| {
            body.extend_from_slice(data);
            Ok(data.len())
        })?;
        transfer.header_function(|line| {
            let line = String::from_utf8_lossy(line).trim_end().to_string();
            // A new status line starts the headers of the next response (a redirect, a proxy's CONNECT).
            if line.starts_with("HTTP/") {
                header_lines.clear();
            }
            header_lines.push(line);
            true
        })?;
        transfer.perform()?;
    }
    let header = |name: &str| {
        header_lines.iter().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.trim()
                .eq_ignore_ascii_case(name)
                .then(|| value.trim().to_string())
        })
    };
    Ok(HttpResponse {
        status: u16::try_from(easy.response_code()?).unwrap_or(0),
        content_type: header("Content-Type"),
        retry_after: header("Retry-After"),
        body,
    })
}
