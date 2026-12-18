//! Reads TMDB's JSON as Kotlin's `nonstrict` kotlinx.serialization configuration does (Kotlin: `data/Json.kt`):
//! unknown keys are ignored, `null` for a field with a default gives the default, numbers and booleans are read as
//! text where a string is expected, quoted numbers as numbers. A missing required field fails with kotlinx's own
//! message, naming the fields, the type's serial name and the path of the object that lacks them. Fields are read in
//! the order the body lists them, as kotlinx reads a body, so the first error is the one kotlinx would report.
//!
//! The body is parsed with serde_json, which keeps the keys' order and the numbers' text. Other errors (a body that
//! isn't JSON, a value of the wrong type) fail as kotlinx's do, with a message of their own (rust/MIGRATION.md,
//! accepted differences).

use serde_json::{Map, Value};

/// Why a body could not be read, as the message after Ktor's "Illegal input: ".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonError(pub String);

pub type JsonResult<T> = Result<T, JsonError>;

/// Parses [body] and reads it with [read], from the root path `$`.
pub fn decode<T>(body: &str, read: impl FnOnce(&Value, &Path) -> JsonResult<T>) -> JsonResult<T> {
    let value: Value = serde_json::from_str(body)
        .map_err(|error| JsonError(format!("Unexpected JSON token: {error}")))?;
    read(&value, &Path::root())
}

/// Where a value is in the body, as kotlinx prints it: `$`, `$.results[0]`, `$.alternative_titles.titles`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Path(String);

impl Path {
    pub fn root() -> Path {
        Path("$".to_string())
    }

    pub fn key(&self, key: &str) -> Path {
        Path(format!("{}.{key}", self.0))
    }

    pub fn index(&self, index: usize) -> Path {
        Path(format!("{}[{index}]", self.0))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The entries of the object at [path], in the body's order.
pub fn object<'v>(value: &'v Value, path: &Path) -> JsonResult<&'v Map<String, Value>> {
    value
        .as_object()
        .ok_or_else(|| JsonError(format!("Expected JSON object at path: {}", path.as_str())))
}

/// Fails as kotlinx does when required fields are missing: [missing] in the order the type declares them.
pub fn require_fields(missing: &[&str], serial_name: &str, path: &Path) -> JsonResult<()> {
    match missing {
        [] => Ok(()),
        [field] => Err(JsonError(format!(
            "Field '{field}' is required for type with serial name '{serial_name}', but it was missing at path: {}",
            path.as_str()
        ))),
        fields => Err(JsonError(format!(
            "Fields [{}] are required for type with serial name '{serial_name}', but they were missing at path: {}",
            fields.join(", "),
            path.as_str()
        ))),
    }
}

/// The required fields among [fields] that are still `None`, for [require_fields].
pub fn missing<'a>(fields: &[(&'a str, bool)]) -> Vec<&'a str> {
    fields
        .iter()
        .filter(|(_, present)| !present)
        .map(|&(name, _)| name)
        .collect()
}

/// A string field: a string, or the text of a number or boolean (lenient).
pub fn string(value: &Value, path: &Path) -> JsonResult<String> {
    match value {
        Value::String(text) => Ok(text.clone()),
        Value::Number(number) => Ok(number.to_string()),
        Value::Bool(flag) => Ok(flag.to_string()),
        _ => Err(JsonError(format!(
            "Expected string literal at path: {}",
            path.as_str()
        ))),
    }
}

/// A nullable string field.
pub fn optional_string(value: &Value, path: &Path) -> JsonResult<Option<String>> {
    match value {
        Value::Null => Ok(None),
        _ => string(value, path).map(Some),
    }
}

/// An `Int` field: a number, or a quoted one, read by kotlinx's rules ([long_literal]), within `Int`'s range.
pub fn int(value: &Value, path: &Path) -> JsonResult<i32> {
    let text = match value {
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        _ => {
            return Err(JsonError(format!(
                "Expected numeric literal at path: {}",
                path.as_str()
            )));
        }
    };
    long_literal(&text)
        .and_then(|number| i32::try_from(number).ok())
        .ok_or_else(|| {
            JsonError(format!(
                "Failed to parse type 'int' for input '{text}' at path: {}",
                path.as_str()
            ))
        })
}

/// A whole number as kotlinx's `consumeNumericLiteral` reads it: an optional `-`, ASCII digits, and an optional
/// exponent (`e` or `E`, then an optional sign and digits), whose value must be whole and fit a `Long`. A `+` sign, a
/// fraction or any other character fails.
pub fn long_literal(text: &str) -> Option<i64> {
    let mut accumulator: i64 = 0;
    let mut exponent: i64 = 0;
    let (mut negative, mut has_exponent, mut exponent_positive) = (false, false, false);
    let chars: Vec<char> = text.chars().collect();
    for (index, &c) in chars.iter().enumerate() {
        match c {
            'e' | 'E' if !has_exponent => {
                if index == 0 {
                    return None;
                }
                has_exponent = true;
                exponent_positive = true;
            }
            '-' if has_exponent => exponent_positive = false,
            '+' if has_exponent => exponent_positive = true,
            '-' => {
                if index != 0 {
                    return None;
                }
                negative = true;
            }
            _ => {
                let digit = i64::from(c.to_digit(10).filter(|_| c.is_ascii_digit())?);
                if has_exponent {
                    exponent = exponent.wrapping_mul(10).wrapping_add(digit);
                } else {
                    // Negative, so that Long.MIN_VALUE fits, as kotlinx accumulates.
                    accumulator = accumulator.wrapping_mul(10).wrapping_sub(digit);
                    if accumulator > 0 {
                        return None;
                    }
                }
            }
        }
    }
    if chars.is_empty() || (negative && chars.len() == 1) {
        return None;
    }
    if has_exponent {
        let power = if exponent_positive {
            10f64.powf(exponent as f64)
        } else {
            10f64.powf(-(exponent as f64))
        };
        let value = accumulator as f64 * power;
        if value > i64::MAX as f64 || value < i64::MIN as f64 || value.floor() != value {
            return None;
        }
        accumulator = value as i64;
    }
    if negative {
        Some(accumulator)
    } else if accumulator != i64::MIN {
        Some(-accumulator)
    } else {
        None
    }
}

/// An `Int` field with a default: `null` gives [default] (coerceInputValues).
pub fn int_or(value: &Value, path: &Path, default: i32) -> JsonResult<i32> {
    match value {
        Value::Null => Ok(default),
        _ => int(value, path),
    }
}

/// A list field with an empty default: `null` gives an empty list (coerceInputValues); each element is read by
/// [element] at its index.
pub fn list<T>(
    value: &Value,
    path: &Path,
    mut element: impl FnMut(&Value, &Path) -> JsonResult<T>,
) -> JsonResult<Vec<T>> {
    match value {
        Value::Null => Ok(Vec::new()),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .map(|(index, item)| element(item, &path.index(index)))
            .collect(),
        _ => Err(JsonError(format!(
            "Expected JSON array at path: {}",
            path.as_str()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq)]
    struct Item {
        id: String,
        count: i32,
        name: Option<String>,
        tags: Vec<String>,
    }

    fn item(value: &Value, path: &Path) -> JsonResult<Item> {
        let (mut id, mut count, mut name, mut tags) = (None, 0, None, Vec::new());
        for (key, value) in object(value, path)? {
            let at = path.key(key);
            match key.as_str() {
                "id" => id = Some(string(value, &at)?),
                "count" => count = int_or(value, &at, 0)?,
                "name" => name = optional_string(value, &at)?,
                "tags" => tags = list(value, &at, string)?,
                _ => {}
            }
        }
        require_fields(&missing(&[("id", id.is_some())]), "Item", path)?;
        Ok(Item {
            id: id.unwrap_or_default(),
            count,
            name,
            tags,
        })
    }

    #[test]
    fn values_are_read_leniently_and_nulls_give_the_defaults() {
        let read = decode(
            r#"{"id": 1.50, "count": "7", "name": null, "tags": [true, "x", 2], "extra": {"a": [1]}}"#,
            item,
        );
        assert_eq!(
            read,
            Ok(Item {
                id: "1.50".to_string(),
                count: 7,
                name: None,
                tags: vec!["true".to_string(), "x".to_string(), "2".to_string()],
            })
        );
        assert_eq!(
            decode(r#"{"id": "a", "count": null, "tags": null}"#, item).map(|it| it.count),
            Ok(0)
        );
    }

    #[test]
    fn whole_numbers_follow_kotlinx() {
        assert_eq!(long_literal("1e2"), Some(100));
        assert_eq!(long_literal("100e-1"), Some(10));
        assert_eq!(long_literal("150e-1"), Some(15));
        assert_eq!(long_literal("33e-1"), None, "3.3 is not whole");
        assert_eq!(long_literal("1E+2"), Some(100));
        assert_eq!(long_literal("1e"), Some(1));
        assert_eq!(long_literal("-7"), Some(-7));
        assert_eq!(long_literal("-9223372036854775808"), Some(i64::MIN));
        for rejected in [
            "+5",
            "1.5",
            "1e-1",
            "e5",
            "-",
            "",
            "1-2",
            "9223372036854775808",
            "\u{0663}",
            " 1",
        ] {
            assert_eq!(long_literal(rejected), None, "{rejected}");
        }
        let at = Path::root();
        assert_eq!(int(&Value::String("5e0".to_string()), &at), Ok(5));
        assert!(int(&serde_json::json!(2147483648_i64), &at).is_err());
    }

    #[test]
    fn a_missing_field_fails_with_kotlinx_message_at_the_first_object_that_lacks_it() {
        let list_of_items = |value: &Value, path: &Path| list(value, path, item);
        assert_eq!(
            decode(r#"[{"id": "a"}, {"count": 1}, {}]"#, list_of_items),
            Err(JsonError(
                "Field 'id' is required for type with serial name 'Item', but it was missing at path: $[1]".to_string()
            ))
        );
        assert_eq!(
            require_fields(&["title", "original_title"], "movie", &Path::root().key("results").index(0)),
            Err(JsonError(
                "Fields [title, original_title] are required for type with serial name 'movie', but they were \
                 missing at path: $.results[0]"
                    .to_string()
            ))
        );
    }
}
