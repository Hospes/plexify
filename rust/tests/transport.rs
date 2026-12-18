//! The real transport of this platform against a local HTTP server that misbehaves as a broken connection would.
//! Ktor's curl engine takes a transfer as answered once its status arrived, with the part of the body that came, so the
//! transport must hand that part over.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

use plexify::data::tmdb::net::system_transport;
use plexify::data::tmdb::url::Target;
use plexify::data::tmdb::{HttpRequest, TransportError};

/// Serves one connection with [reply], then closes it.
fn serve_once(reply: &'static str) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a local port");
    let port = listener.local_addr().expect("an address").port();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("a connection");
        let mut request = [0u8; 4096];
        let _ = stream.read(&mut request);
        stream
            .write_all(reply.as_bytes())
            .expect("the reply is sent");
    });
    port
}

fn request(port: u16) -> HttpRequest {
    HttpRequest {
        target: Target {
            scheme: "http".to_string(),
            user_info: None,
            host: "127.0.0.1".to_string(),
            port: Some(port),
            path: "/3/search/multi".to_string(),
            query: vec![("query".to_string(), "x".to_string())],
        },
        bearer: Some("token".to_string()),
        connect_timeout: Duration::from_secs(5),
        request_timeout: Duration::from_secs(5),
    }
}

#[test]
fn a_chunked_body_cut_short_is_handed_over_as_far_as_it_came() {
    let port = serve_once(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\nc\r\n{\"results\":[\r\n",
    );
    let response = system_transport()
        .get(&request(port))
        .expect("the status arrived");
    assert_eq!(response.status, 200);
    assert_eq!(response.header("content-type"), Some("application/json"));
    assert_eq!(response.body, b"{\"results\":[");
}

#[test]
fn a_body_shorter_than_its_length_is_handed_over_with_the_length() {
    let port = serve_once(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 100\r\n\r\n{\"results\":[",
    );
    let response = system_transport()
        .get(&request(port))
        .expect("the status arrived");
    assert_eq!(response.header("Content-Length"), Some("100"));
    assert_eq!(response.body, b"{\"results\":[");
}

#[test]
fn a_redirect_is_handed_over_not_followed() {
    let port = serve_once(
        "HTTP/1.1 301 Moved Permanently\r\nLocation: /3/moved\r\nContent-Length: 0\r\n\r\n",
    );
    let response = system_transport().get(&request(port)).expect("an answer");
    assert_eq!(
        (response.status, response.header("location")),
        (301, Some("/3/moved"))
    );
}

#[test]
fn a_closed_port_is_a_connection_error() {
    let port = TcpListener::bind("127.0.0.1:0")
        .expect("a port")
        .local_addr()
        .expect("an address")
        .port();
    // The listener is dropped, so nothing answers there.
    match system_transport().get(&request(port)) {
        Err(TransportError::Failed(_)) => {}
        other => panic!("a connection error, not {other:?}"),
    }
}
