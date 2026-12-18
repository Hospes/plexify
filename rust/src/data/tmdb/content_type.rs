//! Whether Ktor reads a response body as JSON, from its `Content-Type` (Ktor 3.6's `ContentType.parse` and the
//! matcher `json()` registers).
//!
//! Ktor parses the header's last comma-separated item. A blank header or `*` is any type, which isn't JSON. A value
//! with no type, no subtype, a space in either, or a slash in the subtype fails as `BadContentTypeFormatException`.
//! JSON is `application/json`, or any type whose subtype ends in `+json`, case aside.

use crate::kotlin::text;

/// What a `Content-Type` value makes of the body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyType {
    Json,
    Other,
    /// Ktor can't parse the value.
    Malformed,
}

pub fn body_type(value: &str) -> BodyType {
    if text::trim(value).is_empty() {
        return BodyType::Other;
    }
    let chars: Vec<char> = value.chars().collect();
    let parts = last_item_value(&chars);
    let Some(slash) = parts.find('/') else {
        return if text::trim(&parts) == "*" {
            BodyType::Other
        } else {
            BodyType::Malformed
        };
    };
    let kind = text::trim(&parts[..slash]);
    let subtype = text::trim(&parts[slash + 1..]);
    if kind.is_empty()
        || kind.contains(' ')
        || subtype.contains(' ')
        || subtype.is_empty()
        || subtype.contains('/')
    {
        return BodyType::Malformed;
    }
    let json = (text::equals_ignore_case(kind, "application")
        && text::equals_ignore_case(subtype, "json"))
        || ends_with_ignore_case(subtype, "+json");
    if json {
        BodyType::Json
    } else {
        BodyType::Other
    }
}

/// `endsWith(suffix, ignoreCase = true)`, counting UTF-16 units as Kotlin does.
fn ends_with_ignore_case(value: &str, suffix: &str) -> bool {
    text::ends_with_ignore_case(value, suffix)
}

/// The value (before its parameters) of the last item Ktor's `parseHeaderValue` finds: items end at commas, and a
/// parameter's quoted value may hold commas.
fn last_item_value(chars: &[char]) -> String {
    let mut last = String::new();
    let mut position = 0;
    while position < chars.len() {
        let start = position;
        let mut value_end: Option<usize> = None;
        loop {
            if position >= chars.len() {
                break;
            }
            match chars[position] {
                ',' => break,
                ';' => {
                    value_end.get_or_insert(position);
                    position = skip_parameter(chars, position + 1);
                }
                _ => position += 1,
            }
        }
        let end = value_end.unwrap_or(position);
        last = text::trim(&chars[start..end].iter().collect::<String>()).to_string();
        if position < chars.len() {
            position += 1; // the comma
        }
    }
    last
}

fn skip_parameter(chars: &[char], start: usize) -> usize {
    let mut position = start;
    while position < chars.len() {
        match chars[position] {
            '=' => return skip_parameter_value(chars, position + 1),
            ';' | ',' => return position,
            _ => position += 1,
        }
    }
    position
}

fn skip_parameter_value(chars: &[char], start: usize) -> usize {
    if start == chars.len() {
        return start;
    }
    if chars[start] == '"' {
        return skip_quoted(chars, start + 1);
    }
    let mut position = start;
    while position < chars.len() {
        match chars[position] {
            ';' | ',' => return position,
            _ => position += 1,
        }
    }
    position
}

fn skip_quoted(chars: &[char], start: usize) -> usize {
    let mut position = start;
    while position < chars.len() {
        match chars[position] {
            '"' if next_is_delimiter_or_end(chars, position) => return position + 1,
            '\\' if position + 1 < chars.len() => {
                position += 2;
                continue;
            }
            _ => {}
        }
        position += 1;
    }
    position
}

fn next_is_delimiter_or_end(chars: &[char], start: usize) -> bool {
    let mut position = start + 1;
    while position < chars.len() && chars[position] == ' ' {
        position += 1;
    }
    position == chars.len() || chars[position] == ';' || chars[position] == ','
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_is_application_json_or_any_plus_json_subtype() {
        for value in [
            "application/json",
            "APPLICATION/JSON; charset=utf-8",
            "application/vnd.tmdb+json",
            "text/x+JSON",
            "text/html, application/json",
            "application/json;",
            "application/ json",
        ] {
            assert_eq!(body_type(value), BodyType::Json, "{value}");
        }
        for value in [
            "text/html",
            "application/jsonp",
            "application/json, text/html",
            "application/json; charset=\"utf,8\", text/html",
            "  ",
            "*",
        ] {
            assert_eq!(body_type(value), BodyType::Other, "{value}");
        }
        for value in [
            "foo",
            "/json",
            "appli cation/json",
            "application/json/x",
            "application/",
            ",",
        ] {
            assert_eq!(body_type(value), BodyType::Malformed, "{value}");
        }
    }
}
