//! libcurl with Schannel on Windows, as in Kotlin: no CA file, so Schannel verifies against the Windows certificate
//! store and checks the revocation of the whole chain, failing when it can't be checked. curl reads the proxy
//! variables itself.

use std::cell::RefCell;

use curl::easy::{Easy, List};

use super::{MAX_REDIRECTS, USER_AGENT};
use crate::data::tmdb::http::{HttpRequest, HttpResponse, Transport, TransportError};

pub struct CurlTransport {
    /// One handle for the run, so its connection is reused.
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
        let mut headers = Vec::new();
        let mut body = Vec::new();
        perform(&mut easy, request, &mut headers, &mut body).map_err(|error| {
            if error.is_operation_timedout() {
                TransportError::Timeout
            } else {
                TransportError::Failed(error.description().to_string())
            }
        })?;
        let status = easy
            .response_code()
            .map_err(|error| TransportError::Failed(error.to_string()))?;
        Ok(HttpResponse {
            status: u16::try_from(status).unwrap_or(0),
            headers,
            body,
        })
    }
}

fn perform(
    easy: &mut Easy,
    request: &HttpRequest,
    headers: &mut Vec<(String, String)>,
    body: &mut Vec<u8>,
) -> Result<(), curl::Error> {
    easy.url(&request.url())?;
    easy.get(true)?;
    easy.useragent(USER_AGENT)?;
    let mut list = List::new();
    list.append("Accept: application/json")?;
    if let Some(token) = &request.bearer {
        list.append(&format!("Authorization: Bearer {token}"))?;
    }
    easy.http_headers(list)?;
    // Every encoding this libcurl can decode.
    easy.accept_encoding("")?;
    // curl sends a custom Authorization header only to the host it was set for.
    easy.follow_location(true)?;
    easy.max_redirections(MAX_REDIRECTS)?;
    easy.connect_timeout(request.connect_timeout)?;
    easy.timeout(request.request_timeout)?;

    let mut transfer = easy.transfer();
    transfer.write_function(|data| {
        body.extend_from_slice(data);
        Ok(data.len())
    })?;
    transfer.header_function(|line| {
        let line = String::from_utf8_lossy(line);
        // A new status line starts the headers of the next response: a redirect's target, or TMDB's after a proxy's.
        if line.starts_with("HTTP/") {
            headers.clear();
        } else if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_string(), value.trim().to_string()));
        }
        true
    })?;
    transfer.perform()
}
