//! TMDB over HTTP for [`TmdbProvider`](super::TmdbProvider) (Kotlin: `TmdbHttp`): authentication, retries, timeouts,
//! a breaker for a TMDB that stopped answering, and the mapping of every failure to a short message without
//! credentials. The requests themselves go through a [`Transport`], so tests can answer them, as Kotlin's do with
//! Ktor's `MockEngine`.

use std::cell::Cell;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::time::Duration;

use serde_json::Value;

use super::content_type::{BodyType, body_type};
use super::credentials::{Source, TmdbCredentials, credentials_rejected};
use super::url::Target;
use crate::data::json::{self, JsonResult, Path};
use crate::data::{ErrorKind, MetadataError, MetadataResult};
use crate::kotlin::text;

/// Tries a request gets after HTTP 429 (Ktor's `retryIf(maxRetries = 3)`); a timeout's share the count.
const MAX_RETRIES: u32 = 3;

/// Requests one call may send, retries and redirects together (Ktor's `HttpSend.maxSendCount`).
const MAX_SEND_COUNT: u32 = 20;

/// One GET request, as the transport sends it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub target: Target,
    /// The read access token, sent as `Authorization: Bearer <token>`.
    pub bearer: Option<String>,
    pub connect_timeout: Duration,
    /// The whole request, body download included.
    pub request_timeout: Duration,
}

impl HttpRequest {
    /// The full URL, the query percent-encoded.
    pub fn url(&self) -> String {
        self.target.url()
    }
}

/// What came back: the status, the headers and the body.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HttpResponse {
    pub status: u16,
    /// Every header of the response, in order.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    /// The first value of the header [name], case aside, as Ktor's `headers[name]`.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// A request that got no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    /// The connect or the request timeout ran out.
    Timeout,
    /// The connection failed (DNS, refused, TLS, …), with the client's message.
    Failed(String),
}

/// Sends a request and waits for its whole answer, within the request's timeouts.
pub trait Transport {
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError>;
}

/// Limits for one TMDB call (Kotlin: `TmdbTimeouts`). Files are processed one after another, so without them a
/// stalled connection would block the whole run.
pub struct TmdbTimeouts {
    pub connect_millis: u64,
    pub request_millis: u64,
    /// Extra tries after a timeout, out of the three retries a call gets (HTTP 429 may use all three).
    pub retries: u32,
    /// Request timeout of an optional lookup (alternative titles), which gets no retry after a timeout.
    pub optional_request_millis: u64,
    /// Requests in a row with no answer after which TMDB counts as unreachable for the run. Optional lookups that get
    /// no answer aren't counted.
    pub unreachable_after: u32,
    /// Waits out the back-off before a retry (1 s, 2 s, 4 s, each plus up to 1 s at random, or a longer Retry-After).
    /// Tests pass one that returns at once.
    pub retry_delay: Box<dyn Fn(u64)>,
}

impl Default for TmdbTimeouts {
    fn default() -> TmdbTimeouts {
        TmdbTimeouts {
            connect_millis: 10_000,
            request_millis: 30_000,
            retries: 1,
            optional_request_millis: 10_000,
            unreachable_after: 3,
            retry_delay: Box::new(|millis| std::thread::sleep(Duration::from_millis(millis))),
        }
    }
}

pub struct TmdbHttp {
    credentials: TmdbCredentials,
    timeouts: TmdbTimeouts,
    transport: Box<dyn Transport>,
    /// Requests in a row that got no answer. Files are processed one after another, so in an outage each would wait
    /// out the timeouts again: from `unreachable_after` on, every request fails at once for the rest of the run. An
    /// optional lookup that gets no answer isn't counted: it has a shorter timeout, so a slow TMDB that still answers
    /// searches would otherwise end the run (an answer to one still counts as an answer).
    unanswered: Cell<u32>,
}

impl TmdbHttp {
    pub fn new(
        credentials: TmdbCredentials,
        timeouts: TmdbTimeouts,
        transport: Box<dyn Transport>,
    ) -> TmdbHttp {
        TmdbHttp {
            credentials,
            timeouts,
            transport,
            unanswered: Cell::new(0),
        }
    }

    fn unreachable(&self) -> bool {
        self.unanswered.get() >= self.timeouts.unreachable_after
    }

    /// [result] with a failure's credentials masked: every result leaves the provider through here (Kotlin:
    /// `catching`).
    pub fn catching<T>(&self, result: MetadataResult<T>) -> MetadataResult<T> {
        result.map_err(|error| self.credentials.redact_error(error))
    }

    /// GET [path] with [query] and check the status. A timeout or a connection error fails with a short message
    /// naming the [action]. An [optional] lookup (alternative titles) only costs a detail when it fails, so it gets a
    /// shorter request timeout and no retry after one.
    pub fn get(
        &self,
        path: &str,
        query: &[(&str, &str)],
        optional: bool,
        action: &dyn Fn() -> String,
    ) -> MetadataResult<(Target, HttpResponse)> {
        if self.unreachable() {
            return Err(MetadataError::new(
                ErrorKind::Unreachable,
                format!(
                    "Not {}: TMDB stopped answering earlier in this run",
                    action()
                ),
            ));
        }
        let request = self.request(path, query, optional);
        let (last, response) = match self.send(request, optional) {
            Ok(response) => response,
            Err(error) => {
                let failure = no_answer(error, action);
                if optional {
                    return Err(failure);
                }
                self.unanswered.set(self.unanswered.get() + 1);
                if self.unreachable() {
                    return Err(MetadataError::new(
                        ErrorKind::Unreachable,
                        format!(
                            "{}; TMDB stopped answering ({} requests in a row), so later lookups in this run fail at \
                             once",
                            failure.message(),
                            self.unanswered.get()
                        ),
                    ));
                }
                return Err(failure);
            }
        };
        self.unanswered.set(0);
        self.ensure_success(&response, action)?;
        Ok((last, response))
    }

    /// GET [path] as [get](TmdbHttp::get) does and read its JSON body with [read]. A body that isn't JSON (no JSON
    /// content type, as curl hands out after a timed-out request) fails as the lookup [action] names. A content type
    /// Ktor can't parse fails as Ktor's `BadContentTypeFormatException`.
    pub fn get_json<T>(
        &self,
        path: &str,
        query: &[(&str, &str)],
        optional: bool,
        action: &dyn Fn() -> String,
        read: impl FnOnce(&Value, &Path) -> JsonResult<T>,
    ) -> MetadataResult<T> {
        let (last, response) = self.get(path, query, optional, action)?;
        let content_type = response.header("Content-Type");
        match content_type.map(body_type) {
            Some(BodyType::Json) => {}
            Some(BodyType::Malformed) => {
                return Err(MetadataError::new(
                    ErrorKind::BadContentType,
                    format!(
                        "Bad Content-Type format: {}",
                        content_type.unwrap_or_default()
                    ),
                ));
            }
            Some(BodyType::Other) | None => {
                // Ktor's message names the URL of the last request, credentials included.
                return Err(MetadataError::new(
                    ErrorKind::IllegalState,
                    format!("TMDB sent a response that could not be read {}", action()),
                )
                .with_cause(format!(
                    "No transformation found, with response from {}",
                    last.url()
                )));
            }
        }
        json::decode(&String::from_utf8_lossy(&response.body), read).map_err(|error| {
            MetadataError::new(
                ErrorKind::JsonConvert,
                format!("Illegal input: {}", error.0),
            )
        })
    }

    fn request(&self, path: &str, query: &[(&str, &str)], optional: bool) -> HttpRequest {
        let mut parameters: Vec<(String, String)> = query
            .iter()
            .map(|&(name, value)| (name.to_string(), value.to_string()))
            .collect();
        // The read access token goes in the header; the v3 API key only when there is no token. Either one alone
        // authenticates every v3 endpoint.
        if self.credentials.access_token.is_none()
            && let Some(key) = &self.credentials.api_key
        {
            parameters.push(("api_key".to_string(), key.clone()));
        }
        HttpRequest {
            target: Target::tmdb(path, parameters),
            bearer: self.credentials.access_token.clone(),
            connect_timeout: Duration::from_millis(self.timeouts.connect_millis),
            request_timeout: Duration::from_millis(if optional {
                self.timeouts.optional_request_millis
            } else {
                self.timeouts.request_millis
            }),
        }
    }

    /// Sends [request] as Ktor does: each hop of a redirect with its own retries, at most [`MAX_SEND_COUNT`] sends in
    /// all. Returns the last hop's request and its response.
    ///
    /// A redirect (301, 302, 303, 307, 308) with a `Location` is followed, as Ktor's `HttpRedirect` follows it: the
    /// query is cleared and the location taken over the URL. It isn't followed from HTTPS to HTTP, and the
    /// `Authorization` header is dropped when the location names another authority.
    fn send(
        &self,
        request: HttpRequest,
        optional: bool,
    ) -> Result<(Target, HttpResponse), TransportError> {
        let mut sent = 0;
        let mut hop = request;
        loop {
            let response = self.send_with_retries(&hop, optional, &mut sent)?;
            let location = match response.status {
                301 | 302 | 303 | 307 | 308 => response.header("Location").map(str::to_string),
                _ => None,
            };
            let Some(location) = location else {
                return Ok((hop.target, response));
            };
            let next = hop.target.redirected(&location);
            if hop.target.is_secure() && !next.is_secure() {
                return Ok((hop.target, response));
            }
            if next.authority() != hop.target.authority() {
                hop.bearer = None;
            }
            hop.target = next;
        }
    }

    /// Sends one hop with Ktor's retries: up to three after HTTP 429, which TMDB answers a burst with (a built-in key
    /// is shared by every user of a release). A timeout gets fewer, from the same count: a stall usually means TMDB or
    /// the network is down, and every try costs the full timeout. An optional lookup gets none after a timeout.
    fn send_with_retries(
        &self,
        request: &HttpRequest,
        optional: bool,
        sent: &mut u32,
    ) -> Result<HttpResponse, TransportError> {
        let mut retry_count: u32 = 0;
        loop {
            if *sent >= MAX_SEND_COUNT {
                return Err(TransportError::Failed(format!(
                    "Max send count {MAX_SEND_COUNT} exceeded. Consider increasing the property maxSendCount if more is \
                     required."
                )));
            }
            *sent += 1;
            let retry_after = match self.transport.get(request).and_then(check_content_length) {
                Ok(response) if response.status == 429 && retry_count < MAX_RETRIES => {
                    response.header("Retry-After").map(str::to_string)
                }
                Ok(response) => return Ok(response),
                Err(TransportError::Timeout)
                    if retry_count < MAX_RETRIES
                        && retry_count < self.timeouts.retries
                        && !optional =>
                {
                    None
                }
                Err(error) => return Err(error),
            };
            retry_count += 1;
            (self.timeouts.retry_delay)(retry_delay_millis(
                retry_count,
                retry_after.as_deref(),
                jitter_millis(),
            ));
        }
    }

    fn ensure_success(
        &self,
        response: &HttpResponse,
        action: &dyn Fn() -> String,
    ) -> MetadataResult<()> {
        match response.status {
            200..=299 => Ok(()),
            401 => Err(credentials_rejected(self.credentials.source)),
            404 => Err(MetadataError::new(
                ErrorKind::NotFound,
                format!("HTTP 404 {}", action()),
            )),
            429 => Err(MetadataError::new(
                ErrorKind::RateLimited,
                if self.credentials.source == Source::BuiltIn {
                    format!(
                        "TMDB rate limit reached (HTTP 429) {}. The built-in key is shared by all Plexify users; set \
                         your own with TMDB_API_ACCESS_TOKEN (see README).",
                        action()
                    )
                } else {
                    format!("HTTP 429 {}", action())
                },
            )),
            status => Err(MetadataError::new(
                ErrorKind::IllegalState,
                format!("HTTP {status} {}", action()),
            )),
        }
    }
}

/// Ktor's check of a response it read whole: a `Content-Length` that isn't the size of the body (as the client hands
/// it over, decoded) fails the request.
fn check_content_length(response: HttpResponse) -> Result<HttpResponse, TransportError> {
    let expected = response
        .header("Content-Length")
        .and_then(text::to_long_or_null);
    match expected {
        Some(expected) if expected >= 0 && expected != response.body.len() as i64 => {
            Err(TransportError::Failed(format!(
                "Content-Length mismatch: expected {expected} bytes, but received {} bytes",
                response.body.len()
            )))
        }
        _ => Ok(response),
    }
}

/// Ktor's exponential delay before retry number [retry]: 1 s, 2 s, 4 s … (at most 60 s), plus [jitter], or the
/// Retry-After header's seconds when that is longer.
pub fn retry_delay_millis(retry: u32, retry_after: Option<&str>, jitter: u64) -> u64 {
    let exponential = 2f64.powi(retry as i32 - 1) * 1000.0;
    let delay = (exponential as i64).min(60_000) + jitter as i64;
    let retry_after = retry_after
        .and_then(text::to_long_or_null)
        .map_or(0, |seconds| seconds.wrapping_mul(1000));
    delay.max(retry_after).max(0) as u64
}

/// Up to a second at random, as Ktor's `Random.nextLong(1000)`.
fn jitter_millis() -> u64 {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(0);
    hasher.finish() % 1000
}

/// What a request that got no answer fails with: a timeout, or a connection error with the client's reason.
fn no_answer(error: TransportError, action: &dyn Fn() -> String) -> MetadataError {
    match error {
        TransportError::Timeout => MetadataError::new(
            ErrorKind::Timeout,
            format!("TMDB request timed out {}", action()),
        ),
        TransportError::Failed(message) => {
            // Ktor's curl engine says "Connection failed for request: <request, URL included>. Reason: <curl error>".
            let reason = message
                .split_once("Reason: ")
                .map_or(message.as_str(), |(_, reason)| reason);
            MetadataError::new(
                ErrorKind::Connection,
                format!("TMDB request failed {}: {reason}", action()),
            )
        }
    }
}

/// A failure after which the next requests would most likely wait as long or be refused too: no answer, or the rate
/// limit (Kotlin: `endsLookups`).
pub fn ends_lookups(error: &MetadataError) -> bool {
    matches!(
        error.kind(),
        ErrorKind::RateLimited
            | ErrorKind::Timeout
            | ErrorKind::Connection
            | ErrorKind::Unreachable
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_back_off_doubles_up_to_a_minute_and_a_longer_retry_after_wins() {
        assert_eq!(retry_delay_millis(1, None, 999), 1999);
        assert_eq!(retry_delay_millis(2, None, 0), 2000);
        assert_eq!(retry_delay_millis(3, Some("3"), 5), 4005);
        assert_eq!(retry_delay_millis(1, Some("3"), 500), 3000);
        assert_eq!(retry_delay_millis(8, None, 0), 60_000);
        assert_eq!(
            retry_delay_millis(1, Some("Wed, 21 Oct 2015 07:28:00 GMT"), 0),
            1000
        );
        assert_eq!(retry_delay_millis(1, Some("-5"), 0), 1000);
        assert!(jitter_millis() < 1000);
    }
}
