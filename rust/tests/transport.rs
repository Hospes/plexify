//! The real transport of this platform against a local HTTP server: what it sends, and what it makes of a redirect, a
//! body cut short and a closed port.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

use plexify::data::tmdb::net::system_transport;
use plexify::data::tmdb::{HttpRequest, TransportError};

/// Serves one connection per reply, in order, and returns what each request said.
fn serve(replies: Vec<String>) -> (u16, thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a local port");
    let port = listener.local_addr().expect("an address").port();
    let server = thread::spawn(move || {
        let mut requests = Vec::new();
        for reply in replies {
            let (mut stream, _) = listener.accept().expect("a connection");
            let mut request = vec![0u8; 8192];
            let read = stream.read(&mut request).unwrap_or(0);
            requests.push(String::from_utf8_lossy(&request[..read]).into_owned());
            stream
                .write_all(reply.as_bytes())
                .expect("the reply is sent");
        }
        requests
    });
    (port, server)
}

fn request(port: u16) -> HttpRequest {
    HttpRequest {
        base_url: format!("http://127.0.0.1:{port}/3/"),
        path: "search/multi".to_string(),
        query: vec![("query".to_string(), "x y".to_string())],
        bearer: Some("token".to_string()),
        connect_timeout: Duration::from_secs(5),
        request_timeout: Duration::from_secs(5),
    }
}

const OK: &str = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";

#[test]
fn a_request_carries_the_token_and_gets_the_body() {
    let (port, server) = serve(vec![OK.to_string()]);
    let response = system_transport().get(&request(port)).expect("an answer");
    assert_eq!(
        (response.status, response.body.as_slice()),
        (200, b"{}".as_slice())
    );
    assert_eq!(response.header("content-type"), Some("application/json"));
    let sent = &server.join().expect("the server ends")[0];
    assert!(
        sent.starts_with("GET /3/search/multi?query=x%20y HTTP/1.1\r\n"),
        "{sent}"
    );
    assert!(
        sent.to_ascii_lowercase()
            .contains("authorization: bearer token\r\n"),
        "{sent}"
    );
}

#[test]
fn a_redirect_on_the_same_host_is_followed_with_the_token() {
    let moved = "HTTP/1.1 301 Moved Permanently\r\nLocation: /3/moved\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
    let (port, server) = serve(vec![moved.to_string(), OK.to_string()]);
    let response = system_transport().get(&request(port)).expect("an answer");
    assert_eq!(response.status, 200);
    let sent = server.join().expect("the server ends");
    assert!(
        sent[1].starts_with("GET /3/moved HTTP/1.1\r\n"),
        "{}",
        sent[1]
    );
    assert!(
        sent[1]
            .to_ascii_lowercase()
            .contains("authorization: bearer token\r\n"),
        "{}",
        sent[1]
    );
}

#[test]
fn a_body_cut_short_is_a_connection_error() {
    let cut = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 100\r\n\r\n{\"results\":[";
    let (port, _server) = serve(vec![cut.to_string()]);
    match system_transport().get(&request(port)) {
        Err(TransportError::Failed(_)) => {}
        other => panic!("a connection error, not {other:?}"),
    }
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
