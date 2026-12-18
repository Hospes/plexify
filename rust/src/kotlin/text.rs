//! Kotlin/Native's character and string rules, where Rust's differ.
//!
//! Kotlin strings are UTF-16: a character outside the Basic Multilingual Plane is two `Char`s (surrogates), and
//! neither is a letter, a digit or whitespace. So every check here treats such a character as none of those.

use std::sync::LazyLock;

use regex::Regex;

static LETTER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A\p{L}\z").expect("valid pattern"));
static DECIMAL_DIGIT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A\p{Nd}\z").expect("valid pattern"));

fn is_bmp(c: char) -> bool {
    (c as u32) <= 0xFFFF
}

fn matches_char(class: &Regex, c: char) -> bool {
    let mut buffer = [0u8; 4];
    class.is_match(c.encode_utf8(&mut buffer))
}

/// `Char.isLetter()`: general category Lu, Ll, Lt, Lm or Lo.
pub fn is_letter(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphabetic();
    }
    is_bmp(c) && matches_char(&LETTER, c)
}

/// `Char.isDigit()`: general category Nd.
pub fn is_digit(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_digit();
    }
    is_bmp(c) && matches_char(&DECIMAL_DIGIT, c)
}

/// `Char.isLetterOrDigit()`.
pub fn is_letter_or_digit(c: char) -> bool {
    is_letter(c) || is_digit(c)
}

/// `Char.isWhitespace()` on Kotlin/Native: U+0009–U+000D, U+001C–U+0020, U+00A0, U+1680, U+2000–U+200A, U+2028,
/// U+2029, U+202F, U+205F and U+3000. Unlike Rust's `char::is_whitespace`, it includes U+001C–U+001F and leaves out
/// U+0085.
pub fn is_whitespace(c: char) -> bool {
    matches!(
        c as u32,
        0x0009..=0x000D
            | 0x001C..=0x0020
            | 0x00A0
            | 0x1680
            | 0x2000..=0x200A
            | 0x2028
            | 0x2029
            | 0x202F
            | 0x205F
            | 0x3000
    )
}

/// `String.trim()`.
pub fn trim(s: &str) -> &str {
    s.trim_matches(is_whitespace)
}

/// `String.trimStart()`.
pub fn trim_start(s: &str) -> &str {
    s.trim_start_matches(is_whitespace)
}

/// `String.trimEnd()`.
pub fn trim_end(s: &str) -> &str {
    s.trim_end_matches(is_whitespace)
}

/// `String.lowercase()`: the full Unicode mapping, final sigma included, as Rust's `to_lowercase` does.
pub fn lowercase(s: &str) -> String {
    s.to_lowercase()
}

/// `Char.uppercaseChar()`: the simple (one-character) mapping; a character without one stays as it is.
///
/// Rust only has the full mapping. It gives the simple one, except for the characters whose full mapping has
/// several characters while a simple one exists. For uppercase those are the Greek letters with ypogegrammeni,
/// mapped here by hand.
pub fn uppercase_char(c: char) -> char {
    if !is_bmp(c) {
        return c;
    }
    let simple = match c as u32 {
        code @ (0x1F80..=0x1F87 | 0x1F90..=0x1F97 | 0x1FA0..=0x1FA7) => char::from_u32(code + 8),
        0x1FB3 => Some('\u{1FBC}'),
        0x1FC3 => Some('\u{1FCC}'),
        0x1FF3 => Some('\u{1FFC}'),
        _ => None,
    };
    simple.or_else(|| single(c.to_uppercase())).unwrap_or(c)
}

/// `Char.lowercaseChar()`: the simple (one-character) mapping; a character without one stays as it is.
///
/// As for [`uppercase_char`], the one character whose full lowercase mapping has several characters while a simple
/// one exists is mapped by hand: İ (U+0130), whose simple lowercase is i.
pub fn lowercase_char(c: char) -> char {
    if !is_bmp(c) {
        return c;
    }
    if c == '\u{0130}' {
        return 'i';
    }
    single(c.to_lowercase()).unwrap_or(c)
}

fn single(mut chars: impl Iterator<Item = char>) -> Option<char> {
    let first = chars.next()?;
    chars.next().is_none().then_some(first)
}

/// `Char.equals(other, ignoreCase = true)`.
pub fn char_equals_ignore_case(a: char, b: char) -> bool {
    if a == b {
        return true;
    }
    let (a_upper, b_upper) = (uppercase_char(a), uppercase_char(b));
    a_upper == b_upper || lowercase_char(a_upper) == lowercase_char(b_upper)
}

/// `String.equals(other, ignoreCase = true)`, compared character by character.
pub fn equals_ignore_case(a: &str, b: &str) -> bool {
    let mut b_chars = b.chars();
    for a_char in a.chars() {
        match b_chars.next() {
            Some(b_char) if char_equals_ignore_case(a_char, b_char) => {}
            _ => return false,
        }
    }
    b_chars.next().is_none()
}

/// `replaceFirstChar { it.uppercase() }`: the first character in upper case, with the full mapping ("ß" → "SS").
pub fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) if is_bmp(first) => first.to_uppercase().chain(chars).collect(),
        _ => word.to_string(),
    }
}

/// `String.substringBeforeLast(delimiter)`: the whole string when it has no delimiter.
pub fn substring_before_last(s: &str, delimiter: char) -> &str {
    s.rfind(delimiter).map_or(s, |index| &s[..index])
}

/// `String.substringBefore(delimiter)`: the whole string when it has no delimiter.
pub fn substring_before(s: &str, delimiter: char) -> &str {
    s.find(delimiter).map_or(s, |index| &s[..index])
}

/// `String.substringAfterLast(delimiter)`: the whole string when it has no delimiter.
pub fn substring_after_last(s: &str, delimiter: char) -> &str {
    s.rfind(delimiter)
        .map_or(s, |index| &s[index + delimiter.len_utf8()..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_and_digits_follow_kotlin() {
        assert!(is_letter('ж'));
        assert!(is_letter('進'));
        assert!(!is_letter('\u{0301}'), "a combining mark is no letter");
        assert!(
            !is_letter('\u{1D538}'),
            "a letter outside the BMP is two surrogates in Kotlin"
        );
        assert!(is_digit('\u{0662}'), "Arabic-Indic digits are Nd");
        assert!(!is_digit('Ⅳ'), "a Roman numeral is Nl, not Nd");
        assert!(!is_letter_or_digit('_'));
    }

    #[test]
    fn whitespace_follows_kotlin() {
        assert!(is_whitespace('\u{001C}'));
        assert!(!is_whitespace('\u{0085}'));
        assert!(is_whitespace('\u{3000}'));
        assert_eq!(trim("\u{001C} a \u{3000}"), "a");
        assert_eq!(trim("a\u{0085}"), "a\u{0085}");
    }

    #[test]
    fn case_rules_follow_kotlin() {
        assert!(
            char_equals_ignore_case('s', '\u{017F}'),
            "long s uppercases to S"
        );
        assert!(
            char_equals_ignore_case('i', '\u{0131}'),
            "dotless i uppercases to I"
        );
        assert!(
            char_equals_ignore_case('i', '\u{0130}'),
            "dotted capital I lowercases to i"
        );
        assert!(
            char_equals_ignore_case('k', '\u{212A}'),
            "the Kelvin sign lowercases to k"
        );
        assert!(!char_equals_ignore_case('a', 'b'));
        assert!(equals_ignore_case("AniLibria", "ANILIBRIA"));
        assert!(!equals_ignore_case("AniLibria", "AniLibri"));
        assert_eq!(
            lowercase("\u{0130}"),
            "i\u{0307}",
            "the full mapping, as String.lowercase()"
        );
        assert_eq!(
            lowercase_char('\u{0130}'),
            'i',
            "the simple mapping, as Char.lowercaseChar()"
        );
        assert_eq!(uppercase_char('\u{1F80}'), '\u{1F88}');
        assert_eq!(
            uppercase_char('\u{00DF}'),
            '\u{00DF}',
            "ß has no simple uppercase"
        );
        assert_eq!(capitalize("\u{017F}pecial"), "Special");
        assert_eq!(capitalize("cut"), "Cut");
    }

    #[test]
    fn substrings_follow_kotlin() {
        assert_eq!(substring_before_last("a.b.c", '.'), "a.b");
        assert_eq!(substring_before_last("abc", '.'), "abc");
        assert_eq!(substring_before("a.b.c", '.'), "a");
        assert_eq!(substring_after_last("a b c", ' '), "c");
        assert_eq!(substring_after_last("abc", ' '), "abc");
    }
}
