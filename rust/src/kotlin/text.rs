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

/// The length of [s] in UTF-16 units, as Kotlin's `String.length` counts it.
pub fn utf16_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// `String.padStart(length, padChar)`: [s] with [pad] in front until it is [length] UTF-16 units long.
pub fn pad_start(s: &str, length: usize, pad: char) -> String {
    let missing = length.saturating_sub(utf16_len(s));
    std::iter::repeat_n(pad, missing).chain(s.chars()).collect()
}

/// `String.endsWith(suffix, ignoreCase = true)`, compared character by character with `Char.equals(ignoreCase)`.
pub fn ends_with_ignore_case(s: &str, suffix: &str) -> bool {
    let (mut s_chars, mut suffix_chars) = (s.chars().rev(), suffix.chars().rev());
    loop {
        match (suffix_chars.next(), s_chars.next()) {
            (None, _) => return true,
            (Some(a), Some(b)) if char_equals_ignore_case(a, b) => {}
            _ => return false,
        }
    }
}

/// The value of a decimal digit (general category Nd), as `Char.digitToIntOrNull()` reads it: its place in its run of
/// ten digits. `None` for anything else, a char outside the BMP included (two `Char`s in Kotlin).
pub fn digit_value(c: char) -> Option<u32> {
    if !is_digit(c) {
        return None;
    }
    let code = u32::from(c);
    let mut start = code;
    while start > 0 && char::from_u32(start - 1).is_some_and(is_digit) {
        start -= 1;
    }
    Some((code - start) % 10)
}

/// `String.toIntOrNull()`: an optional sign, then decimal digits of any script (Nd), within `Int`'s range.
pub fn to_int_or_null(s: &str) -> Option<i32> {
    signed_value(s, i128::from(i32::MIN), i128::from(i32::MAX)).map(|value| value as i32)
}

/// `String.toLongOrNull()`: as [to_int_or_null], within `Long`'s range.
pub fn to_long_or_null(s: &str) -> Option<i64> {
    signed_value(s, i128::from(i64::MIN), i128::from(i64::MAX)).map(|value| value as i64)
}

fn signed_value(s: &str, min: i128, max: i128) -> Option<i128> {
    let (negative, digits) = match s.chars().next()? {
        '-' => (true, &s[1..]),
        '+' => (false, &s[1..]),
        _ => (false, s),
    };
    let mut value: i128 = 0;
    let mut any = false;
    for c in digits.chars() {
        value = value * 10 + i128::from(digit_value(c)?);
        if value > max + 1 {
            return None;
        }
        any = true;
    }
    if !any {
        return None;
    }
    let value = if negative { -value } else { value };
    (min..=max).contains(&value).then_some(value)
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
    fn numbers_follow_kotlin() {
        assert_eq!(to_int_or_null("2010"), Some(2010));
        assert_eq!(to_int_or_null("+2010"), Some(2010));
        assert_eq!(to_int_or_null("-2147483648"), Some(i32::MIN));
        assert_eq!(to_int_or_null("2147483648"), None);
        assert_eq!(
            to_int_or_null("\u{0662}\u{0660}\u{0661}\u{0660}"),
            Some(2010),
            "Arabic-Indic digits"
        );
        assert_eq!(
            to_int_or_null("\u{FF12}\u{FF10}"),
            Some(20),
            "fullwidth digits"
        );
        assert_eq!(
            to_int_or_null("\u{1D7CE}"),
            None,
            "a digit outside the BMP is two Chars"
        );
        assert_eq!(to_int_or_null("+"), None);
        assert_eq!(to_long_or_null("-9223372036854775808"), Some(i64::MIN));
        assert_eq!(to_long_or_null("9223372036854775808"), None);
        assert_eq!(to_long_or_null("\u{0663}"), Some(3));
        assert_eq!(to_long_or_null("3s"), None);
        assert_eq!(to_int_or_null(""), None);
        assert_eq!(to_int_or_null(" 1"), None);
        assert_eq!(pad_start("7", 2, '0'), "07");
        assert_eq!(utf16_len("\u{1D538}a"), 3);
        assert!(ends_with_ignore_case("a.{EXT}", ".{ext}"));
        assert!(!ends_with_ignore_case("{ext}", ".{ext}"));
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
