//! The real transport of this platform against a local HTTP server: what it sends, and what it makes of a redirect, a
//! body cut short, a server that stalls and a closed port. The clients read proxies from the environment, so the tests
//! are skipped where one would take the local requests ([no_proxy_in_the_way]).

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

use plexify::data::tmdb::net::system_transport;
use plexify::data::tmdb::{HttpRequest, TransportError};

/// How the server answers one connection.
enum Reply {
    /// Sends this, then closes the connection.
    Send(&'static str),
    /// Sends this, then keeps the connection open without a word.
    SendThenStall(&'static str),
}

/// Serves one connection per reply, in order, and returns what each request said.
fn serve(replies: Vec<Reply>) -> (u16, thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a local port");
    let port = listener.local_addr().expect("an address").port();
    let server = thread::spawn(move || {
        let mut requests = Vec::new();
        for reply in replies {
            let (mut stream, _) = listener.accept().expect("a connection");
            requests.push(read_request(&mut stream));
            match reply {
                Reply::Send(text) => {
                    let _ = stream.write_all(text.as_bytes());
                }
                Reply::SendThenStall(text) => {
                    let _ = stream.write_all(text.as_bytes());
                    thread::sleep(Duration::from_secs(5));
                }
            }
        }
        requests
    });
    (port, server)
}

/// The request's head, up to the blank line that ends it.
fn read_request(stream: &mut TcpStream) -> String {
    let mut request = Vec::new();
    let mut byte = [0u8; 1];
    while !request.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
        request.push(byte[0]);
    }
    String::from_utf8_lossy(&request).into_owned()
}

/// Whether the environment leaves local requests alone: a proxy variable without a `NO_PROXY` for 127.0.0.1 would
/// send them to the proxy.
fn no_proxy_in_the_way() -> bool {
    let set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    let proxied = ["http_proxy", "HTTP_PROXY", "all_proxy", "ALL_PROXY"]
        .into_iter()
        .any(set);
    let excluded = ["no_proxy", "NO_PROXY"].into_iter().any(|name| {
        std::env::var(name).is_ok_and(|value| {
            value == "*" || value.split(',').any(|host| host.trim() == "127.0.0.1")
        })
    });
    if proxied && !excluded {
        eprintln!("skipped: a proxy variable is set without NO_PROXY for 127.0.0.1");
        return false;
    }
    true
}

fn request(port: u16) -> HttpRequest {
    HttpRequest {
        base_url: format!("http://127.0.0.1:{port}/3/"),
        path: "search/multi".to_string(),
        query: vec![("query".to_string(), "x y".to_string())],
        bearer: Some("token".to_string()),
        connect_timeout: Duration::from_secs(2),
        request_timeout: Duration::from_secs(2),
    }
}

const OK: &str = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";

#[test]
fn a_request_carries_the_token_and_gets_the_body() {
    if !no_proxy_in_the_way() {
        return;
    }
    let (port, server) = serve(vec![Reply::Send(OK)]);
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
    if !no_proxy_in_the_way() {
        return;
    }
    let moved = "HTTP/1.1 301 Moved Permanently\r\nLocation: /3/moved\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
    let (port, server) = serve(vec![Reply::Send(moved), Reply::Send(OK)]);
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
    if !no_proxy_in_the_way() {
        return;
    }
    let cut = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 100\r\n\r\n{\"results\":[";
    let (port, _server) = serve(vec![Reply::Send(cut)]);
    match system_transport().get(&request(port)) {
        Err(TransportError::Failed(_)) => {}
        other => panic!("a connection error, not {other:?}"),
    }
}

#[test]
fn a_closed_port_is_a_connection_error() {
    if !no_proxy_in_the_way() {
        return;
    }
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

#[test]
fn a_server_that_never_answers_times_out() {
    if !no_proxy_in_the_way() {
        return;
    }
    let (port, _server) = serve(vec![Reply::SendThenStall("")]);
    assert_eq!(
        system_transport().get(&request(port)),
        Err(TransportError::Timeout)
    );
}

#[test]
fn a_body_that_stops_arriving_times_out() {
    if !no_proxy_in_the_way() {
        return;
    }
    let stalled = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 100\r\n\r\n{\"results\":[";
    let (port, _server) = serve(vec![Reply::SendThenStall(stalled)]);
    assert_eq!(
        system_transport().get(&request(port)),
        Err(TransportError::Timeout)
    );
}
