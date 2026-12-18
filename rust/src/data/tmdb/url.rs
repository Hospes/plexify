//! Where a TMDB request goes, and where a redirect sends it next, as Ktor's `URLBuilder` builds the URL: a path
//! relative to `https://api.themoviedb.org/3/`, and a redirect's `Location` taken over the previous URL with its query
//! cleared (Ktor's `HttpRedirect`).

/// A request's URL: the parts Ktor keeps apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub scheme: String,
    /// The `user:password` before the host, as written.
    pub user_info: Option<String>,
    /// As written: Ktor doesn't lowercase it.
    pub host: String,
    /// The port the URL names; `None` for the scheme's own.
    pub port: Option<u16>,
    /// Percent-encoded, starting with `/`.
    pub path: String,
    /// The query parameters, decoded, in order.
    pub query: Vec<(String, String)>,
}

impl Target {
    /// `https://api.themoviedb.org/3/<path>`, [path] encoded as Ktor encodes a path.
    pub fn tmdb(path: &str, query: Vec<(String, String)>) -> Target {
        Target {
            scheme: "https".to_string(),
            user_info: None,
            host: super::net::HOST.to_string(),
            port: None,
            path: format!("/3/{}", encode_path(path)),
            query,
        }
    }

    pub fn default_port(&self) -> u16 {
        match self.scheme.as_str() {
            "https" | "wss" => 443,
            "http" | "ws" => 80,
            _ => 0,
        }
    }

    /// The port a connection uses.
    pub fn effective_port(&self) -> u16 {
        self.port.unwrap_or_else(|| self.default_port())
    }

    /// Ktor's `authority`: the user info and the host, with the port when it isn't the scheme's own.
    pub fn authority(&self) -> String {
        let mut authority = String::new();
        if let Some(user_info) = &self.user_info {
            authority.push_str(user_info);
            authority.push('@');
        }
        authority.push_str(&self.host);
        if let Some(port) = self.port.filter(|&port| port != self.default_port()) {
            authority.push_str(&format!(":{port}"));
        }
        authority
    }

    pub fn is_secure(&self) -> bool {
        self.scheme == "https" || self.scheme == "wss"
    }

    /// The URL a client sends, the query percent-encoded.
    pub fn url(&self) -> String {
        let mut url = format!("{}://{}{}", self.scheme, self.authority(), self.path);
        for (index, (name, value)) in self.query.iter().enumerate() {
            url.push(if index == 0 { '?' } else { '&' });
            url.push_str(&encode_query_component(name));
            url.push('=');
            url.push_str(&encode_query_component(value));
        }
        url
    }

    /// Where a redirect to [location] goes from here: Ktor clears the query, then takes the location over the URL. An
    /// absolute location replaces it all, `//host/…` keeps the scheme, `/path` keeps the host, and a relative path
    /// replaces the last segment. The location's own query becomes the query; a fragment is dropped.
    pub fn redirected(&self, location: &str) -> Target {
        let mut next = Target {
            query: Vec::new(),
            ..self.clone()
        };
        let location = location.split('#').next().unwrap_or_default();
        let (rest, query) = match location.split_once('?') {
            Some((rest, query)) => (rest, Some(query)),
            None => (location, None),
        };
        let rest = match scheme_of(rest) {
            Some(scheme) => {
                next.scheme = scheme.to_ascii_lowercase();
                &rest[scheme.len() + 1..]
            }
            None => rest,
        };
        let path = match rest.strip_prefix("//") {
            Some(after) => {
                let end = after.find('/').unwrap_or(after.len());
                next.set_authority(&after[..end]);
                &after[end..]
            }
            None => rest,
        };
        if path.starts_with('/') {
            next.path = path.to_string();
        } else if !path.is_empty() {
            let directory = next
                .path
                .rfind('/')
                .map_or("/", |slash| &next.path[..=slash]);
            next.path = format!("{directory}{path}");
        }
        if let Some(query) = query {
            next.query = parse_query(query);
        }
        next
    }

    fn set_authority(&mut self, authority: &str) {
        let (user_info, host_port) = match authority.rsplit_once('@') {
            Some((user_info, host_port)) => (Some(user_info.to_string()), host_port),
            None => (None, authority),
        };
        self.user_info = user_info;
        let (host, port) = match host_port.rsplit_once(':') {
            Some((host, port)) if !host.ends_with(']') || host.starts_with('[') => {
                match port.parse() {
                    Ok(port) => (host, Some(port)),
                    Err(_) => (host_port, None),
                }
            }
            _ => (host_port, None),
        };
        self.host = host.to_string();
        self.port = port;
    }
}

/// The scheme a location starts with ("https" of "https://…"), if it has one.
fn scheme_of(location: &str) -> Option<&str> {
    let colon = location.find(':')?;
    let scheme = &location[..colon];
    let mut chars = scheme.chars();
    let valid = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    (valid && location[colon + 1..].starts_with("//")).then_some(scheme)
}

/// `name=value&…`, decoded, with `+` as a space.
fn parse_query(query: &str) -> Vec<(String, String)> {
    query
        .split('&')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let (name, value) = part.split_once('=').unwrap_or((part, ""));
            (decode_query_component(name), decode_query_component(value))
        })
        .collect()
}

fn decode_query_component(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => decoded.push(b' '),
            b'%' if index + 2 < bytes.len()
                && hex_pair(bytes[index + 1], bytes[index + 2]).is_some() =>
            {
                decoded.push(hex_pair(bytes[index + 1], bytes[index + 2]).unwrap_or_default());
                index += 2;
            }
            byte => decoded.push(byte),
        }
        index += 1;
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn hex_pair(high: u8, low: u8) -> Option<u8> {
    let digit = |byte: u8| (byte as char).to_digit(16);
    Some((digit(high)? * 16 + digit(low)?) as u8)
}

/// Ktor's `encodeURLParameter(spaceToPlus = true)`: a space becomes `+`, and everything but the unreserved characters
/// of RFC 3986 is percent-encoded.
pub fn encode_query_component(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b' ' => encoded.push('+'),
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                encoded.push(byte as char)
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

/// Ktor's `encodeURLPath`: keeps the characters a path may hold and `%XX` escapes already there, and encodes the rest.
fn encode_path(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut encoded = String::with_capacity(path.len());
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        let kept = byte.is_ascii_alphanumeric() || b"/!$&'()*+,;=-._~:@".contains(&byte);
        if kept {
            encoded.push(byte as char);
        } else if byte == b'%'
            && index + 2 < bytes.len()
            && hex_pair(bytes[index + 1], bytes[index + 2]).is_some()
        {
            encoded.push_str(&path[index..index + 3]);
            index += 2;
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
        index += 1;
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search() -> Target {
        Target::tmdb("search/multi", vec![("query".to_string(), "x".to_string())])
    }

    #[test]
    fn a_tmdb_target_is_relative_to_the_api() {
        let target = Target::tmdb(
            "find/tt 1%41",
            vec![("q".to_string(), "M*A*S*H & Co+ é".to_string())],
        );
        assert_eq!(target.path, "/3/find/tt%201%41");
        assert_eq!(
            target.url(),
            "https://api.themoviedb.org/3/find/tt%201%41?q=M%2AA%2AS%2AH+%26+Co%2B+%C3%A9"
        );
    }

    #[test]
    fn a_redirect_clears_the_query_and_takes_the_location_over() {
        let next = search().redirected("/3/a%20b?q=a+b&q=c%26d#top");
        assert_eq!(
            (next.path.as_str(), next.host.as_str()),
            ("/3/a%20b", "api.themoviedb.org")
        );
        assert_eq!(
            next.query,
            [
                ("q".to_string(), "a b".to_string()),
                ("q".to_string(), "c&d".to_string())
            ]
        );

        assert_eq!(search().redirected("moved").path, "/3/search/moved");
        assert!(search().redirected("moved").query.is_empty());

        let other = search().redirected("http://user@Other.example.org:8080/x");
        assert_eq!(other.url(), "http://user@Other.example.org:8080/x");
        assert!(!other.is_secure());

        let same = search().redirected("https://api.themoviedb.org:443/3/x");
        assert_eq!(
            (same.authority(), same.effective_port()),
            ("api.themoviedb.org".to_string(), 443)
        );
        let relative = search().redirected("//api.themoviedb.org:8443/3/x");
        assert_eq!(relative.authority(), "api.themoviedb.org:8443");
        assert_eq!(relative.scheme, "https");
    }
}
