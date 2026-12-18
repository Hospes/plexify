//! Kotlin/Native's character and string rules, where Rust's differ, on Kotlin's own Unicode data ([`unicode`]).
//!
//! Kotlin strings are UTF-16: a character outside the Basic Multilingual Plane is two `Char`s (surrogates), and
//! neither is a letter, a digit or whitespace. So every `Char` check here treats such a character as none of those.

use super::unicode;

/// `Char.isLetter()`: general category Lu, Ll, Lt, Lm or Lo.
pub fn is_letter(c: char) -> bool {
    matches!(unicode::category(c), Some("Lu" | "Ll" | "Lt" | "Lm" | "Lo"))
}

/// `Char.isDigit()`: general category Nd.
pub fn is_digit(c: char) -> bool {
    unicode::category(c) == Some("Nd")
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

/// `String.lowercase()`: per code point, with İ as "i̇" and a final sigma as ς (Kotlin's `lowercaseImpl`).
pub fn lowercase(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut result = String::with_capacity(s.len());
    for (index, &c) in chars.iter().enumerate() {
        if c == '\u{03A3}' && is_final_sigma(&chars, index) {
            result.push('\u{03C2}');
        } else {
            match unicode::lowercase_code_point(c) {
                Some(lower) => result.extend(lower),
                None => result.push(c),
            }
        }
    }
    result
}

/// Whether the Σ at [index] ends a word (Kotlin's `isFinalSigmaAt`): a cased character before it and none after it,
/// case-ignorable characters skipped.
fn is_final_sigma(chars: &[char], index: usize) -> bool {
    let before = chars[..index]
        .iter()
        .rev()
        .find(|&&c| !unicode::is_case_ignorable(c));
    if !before.is_some_and(|&c| unicode::is_cased(c)) {
        return false;
    }
    let after = chars[index + 1..]
        .iter()
        .find(|&&c| !unicode::is_case_ignorable(c));
    !after.is_some_and(|&c| unicode::is_cased(c))
}

/// `Char.uppercaseChar()`: the simple (one-character) mapping.
pub fn uppercase_char(c: char) -> char {
    unicode::uppercase_char(c)
}

/// `Char.lowercaseChar()`: the simple (one-character) mapping.
pub fn lowercase_char(c: char) -> char {
    unicode::lowercase_char(c)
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

/// `replaceFirstChar { it.uppercase() }`: the first character in upper case, with the full mapping ("ß" → "SS"). A
/// first character outside the BMP is a high surrogate in Kotlin, which `uppercase()` leaves as it is.
pub fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next().and_then(unicode::uppercase) {
        Some(upper) => upper.iter().copied().chain(chars).collect(),
        None => word.to_string(),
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
