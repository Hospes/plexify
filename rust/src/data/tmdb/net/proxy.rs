//! The proxy ureq reaches TMDB through on Linux, from the environment as curl reads it. ureq would choose one itself, but
//! it also takes `http_proxy`, which systems set for `http://` addresses only, and refuses some values curl accepts.

use percent_encoding::percent_decode_str;
use ureq::{Proxy, ProxyProtocol};

/// The port of a proxy that names none, as in curl.
const DEFAULT_PORT: u16 = 1080;
const DEFAULT_HTTPS_PORT: u16 = 443;

/// The proxy for an HTTPS request to [host]. One that can't be used is an error instead of being passed over: the user
/// asked for it, and going around it may show the request to a network it was meant to be kept from. The error names
/// the variable, not its value, which may hold a password.
pub fn from_env(host: &str, env: impl Fn(&str) -> Option<String>) -> Result<Option<Proxy>, String> {
    let Some((name, value)) = choose(host, env) else {
        return Ok(None);
    };
    match parse(&value) {
        Some(proxy) => Ok(Some(proxy)),
        None => Err(format!("{name} doesn't name a proxy Plexify can use")),
    }
}

/// The variable that names the proxy, and its value: `https_proxy`, else `all_proxy`, each in lower case first and an
/// empty one skipped, unless `no_proxy` names the [host].
fn choose(host: &str, env: impl Fn(&str) -> Option<String>) -> Option<(&'static str, String)> {
    let set = |name: &str| env(name).filter(|value| !value.is_empty());
    let (name, proxy) = ["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY"]
        .into_iter()
        .find_map(|name| Some((name, set(name)?)))?;
    let exempt = set("no_proxy")
        .or_else(|| set("NO_PROXY"))
        .is_some_and(|list| is_exempt(host, &list));
    (!exempt).then_some((name, proxy))
}

/// Whether a `no_proxy` [list] covers [host]: `*` alone, or a domain [host] is or is under, with or without a dot at
/// either end. Commas and spaces separate the entries.
fn is_exempt(host: &str, list: &str) -> bool {
    let host = host.to_ascii_lowercase();
    list == "*"
        || list.split([',', ' ', '\t']).any(|entry| {
            let entry = entry.to_ascii_lowercase();
            let entry = entry.strip_suffix('.').unwrap_or(&entry);
            let domain = entry.strip_prefix('.').unwrap_or(entry);
            host == domain || (!domain.is_empty() && host.ends_with(&format!(".{domain}")))
        })
}

/// `[scheme://][user[:password]@]host[:port][/…]`. ureq takes the same form but parses it as a strict URL, so a user
/// written `DOMAIN\name` or an address that ends in a slash without a scheme would fail there.
fn parse(value: &str) -> Option<Proxy> {
    let (scheme, rest) = value.split_once("://").unwrap_or(("http", value));
    let protocol = ProxyProtocol::try_from(scheme).ok()?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let (login, address) = match authority.rsplit_once('@') {
        Some((login, address)) => (Some(login), address),
        None => (None, authority),
    };
    // The colons of an IPv6 address are inside its brackets.
    let (host, port) = match address.rfind(':') {
        Some(colon) if !address[colon..].contains(']') => {
            (&address[..colon], Some(&address[colon + 1..]))
        }
        _ => (address, None),
    };
    if host.is_empty() || (host.starts_with('[') && !host.ends_with(']')) {
        return None;
    }
    let port = match port {
        // `parse` alone would take "+3128".
        Some(port) if port.bytes().all(|digit| digit.is_ascii_digit()) => port.parse().ok()?,
        Some(_) => return None,
        None if protocol == ProxyProtocol::Https => DEFAULT_HTTPS_PORT,
        None => DEFAULT_PORT,
    };
    let mut proxy = Proxy::builder(protocol).host(host).port(port);
    if let Some(login) = login {
        let decoded = |text| percent_decode_str(text).decode_utf8().ok();
        let (user, password) = login.split_once(':').unwrap_or((login, ""));
        proxy = proxy
            .username(&decoded(user)?)
            .password(&decoded(password)?);
    }
    proxy.build().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: &str = "api.themoviedb.org";

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
        }
    }

    #[test]
    fn the_proxy_is_the_one_for_https_and_http_proxy_does_not_count() {
        let chosen = |pairs: &[(&str, &str)]| choose(HOST, env(pairs)).map(|(name, _)| name);
        assert_eq!(chosen(&[]), None);
        assert_eq!(chosen(&[("http_proxy", "h"), ("HTTP_PROXY", "h")]), None);
        assert_eq!(
            chosen(&[("ALL_PROXY", "a"), ("HTTPS_PROXY", "s")]),
            Some("HTTPS_PROXY")
        );
        assert_eq!(
            chosen(&[("HTTPS_PROXY", "s"), ("https_proxy", "s")]),
            Some("https_proxy")
        );
        assert_eq!(
            chosen(&[("https_proxy", ""), ("all_proxy", "a")]),
            Some("all_proxy")
        );
    }

    #[test]
    fn no_proxy_exempts_a_host_and_the_domains_it_is_under() {
        for list in [
            "api.themoviedb.org",
            "themoviedb.org",
            ".themoviedb.org",
            "TheMovieDB.org.",
            "localhost, api.themoviedb.org",
            "localhost themoviedb.org",
            "*",
        ] {
            assert!(is_exempt(HOST, list), "{list:?}");
        }
        for list in [
            "",
            ",",
            ".",
            "moviedb.org",
            "www.themoviedb.org",
            "themoviedb.org..",
            "localhost,*",
            " *",
        ] {
            assert!(!is_exempt(HOST, list), "{list:?}");
        }
        let lower_case_wins = [
            ("https_proxy", "p"),
            ("no_proxy", "localhost"),
            ("NO_PROXY", "*"),
        ];
        assert!(choose(HOST, env(&lower_case_wins)).is_some());
    }

    #[test]
    fn a_proxy_is_read_as_curl_reads_it() {
        let read = |value: &str| {
            let proxy = parse(value).unwrap_or_else(|| panic!("{value}"));
            let login = proxy
                .username()
                .map(|user| format!("{user}:{}", proxy.password().unwrap_or("none")));
            (
                proxy.protocol(),
                proxy.host().to_string(),
                proxy.port(),
                login,
            )
        };
        let http = |host: &str, port, login: Option<&str>| {
            (
                ProxyProtocol::Http,
                host.to_string(),
                port,
                login.map(str::to_string),
            )
        };
        assert_eq!(read("http://proxy:3128"), http("proxy", 3128, None));
        assert_eq!(read("127.0.0.1:3128/"), http("127.0.0.1", 3128, None));
        assert_eq!(read("HTTP://proxy"), http("proxy", 1080, None));
        assert_eq!(read("http://[::1]:3128"), http("[::1]", 3128, None));
        assert_eq!(read("http://[::1]"), http("[::1]", 1080, None));
        assert_eq!(
            read("user:pw@proxy:3128/"),
            http("proxy", 3128, Some("user:pw"))
        );
        assert_eq!(
            read("http://DOM\\jos\u{e9}:p^|{}'@w@proxy:8080"),
            http("proxy", 8080, Some("DOM\\jos\u{e9}:p^|{}'@w"))
        );
        assert_eq!(
            read("http://a%40b:p%3Aw@proxy:1"),
            http("proxy", 1, Some("a@b:p:w"))
        );
        assert_eq!(
            read("socks5h://user@proxy"),
            (
                ProxyProtocol::Socks5h,
                "proxy".to_string(),
                1080,
                Some("user:".to_string())
            )
        );
        assert_eq!(read("https://proxy").2, 443);
    }

    #[test]
    fn a_proxy_that_cant_be_used_is_an_error_without_its_value() {
        for value in [
            "ftp://me:secret@proxy:1",
            "http://me:secret@",
            "http://me:secret@proxy:99999",
            "http://me:secret@proxy:+1",
            "http://me:secret@proxy:",
            "http://me:secret@[::1]3128",
            // One slash too few: "http" would be the host.
            "http:/me:secret@proxy:1",
            "http://me:secret@bad host:1",
            "http://me:secret%ff@proxy:1",
        ] {
            let error = from_env(HOST, env(&[("HTTPS_PROXY", value)])).expect_err(value);
            assert_eq!(error, "HTTPS_PROXY doesn't name a proxy Plexify can use");
        }
    }
}
