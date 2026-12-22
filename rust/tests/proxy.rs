//! The proxy a run reaches TMDB through, from the environment: the built program against a local proxy that refuses, so
//! nothing leaves this computer. Both platforms' clients choose the same one (curl on Windows, ureq on Linux).

use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Command, Output};
use std::thread;
use std::time::{Duration, Instant};

const PROXY_VARIABLES: [&str; 8] = [
    "http_proxy",
    "HTTP_PROXY",
    "https_proxy",
    "HTTPS_PROXY",
    "all_proxy",
    "ALL_PROXY",
    "no_proxy",
    "NO_PROXY",
];

/// A proxy that refuses the first connection, and gives what it was asked: `None` when nothing came.
fn refusing_proxy() -> (u16, thread::JoinHandle<Option<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a local port");
    let port = listener.local_addr().expect("an address").port();
    listener.set_nonblocking(true).expect("non-blocking");
    let server = thread::spawn(move || {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(30) {
            let Ok((mut stream, _)) = listener.accept() else {
                thread::sleep(Duration::from_millis(10));
                continue;
            };
            stream.set_nonblocking(false).expect("blocking");
            let mut request = Vec::new();
            let mut byte = [0u8; 1];
            while !request.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
                request.push(byte[0]);
            }
            let _ = stream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n");
            return Some(String::from_utf8_lossy(&request).into_owned());
        }
        None
    });
    (port, server)
}

fn run(variables: &[(&str, String)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_plexify"));
    for name in PROXY_VARIABLES {
        command.env_remove(name);
    }
    for (name, value) in variables {
        command.env(name, value);
    }
    command
        .env("TMDB_API_KEY", "dummy")
        .args(["--test", "missing-source", "missing-library"])
        .output()
        .expect("the program runs")
}

fn printed(output: &Output) -> String {
    let text = [output.stdout.as_slice(), output.stderr.as_slice()].concat();
    String::from_utf8_lossy(&text).into_owned()
}

#[test]
fn tmdb_is_reached_through_the_proxy_for_https() {
    let all = TcpListener::bind("127.0.0.1:0").expect("a local port");
    all.set_nonblocking(true).expect("non-blocking");
    let all_port = all.local_addr().expect("an address").port();
    let (https, https_asked) = refusing_proxy();
    let output = run(&[
        ("ALL_PROXY", format!("http://127.0.0.1:{all_port}")),
        (
            "HTTPS_PROXY",
            format!("http://DOMAIN\\me:s3cret@127.0.0.1:{https}/"),
        ),
    ]);

    let request = https_asked.join().expect("the proxy ran").expect("asked");
    assert!(
        request.starts_with("CONNECT api.themoviedb.org:443 "),
        "{request}"
    );
    let login = request
        .lines()
        .filter_map(|line| line.split_once(": "))
        .find(|(name, _)| name.eq_ignore_ascii_case("proxy-authorization"))
        .map(|(_, value)| value);
    // DOMAIN\me:s3cret
    assert_eq!(login, Some("Basic RE9NQUlOXG1lOnMzY3JldA=="), "{request}");
    assert_eq!(output.status.code(), Some(1));
    assert!(!printed(&output).contains("s3cret"), "{}", printed(&output));
    assert!(all.accept().is_err(), "ALL_PROXY was used too");
}

#[test]
fn a_proxy_that_cant_be_used_stops_the_run_and_its_password_isnt_printed() {
    let output = run(&[("HTTPS_PROXY", "ftp://me:s3cret@127.0.0.1:9".to_string())]);
    let text = printed(&output);
    assert_eq!(output.status.code(), Some(1), "{text}");
    assert!(text.contains("TMDB is unreachable"), "{text}");
    assert!(!text.contains("s3cret"), "{text}");
}
