//! Kotlin/Native's `Regex`, on top of `fancy-regex`.
//!
//! [`KotlinRegex::new`] takes a pattern written for Kotlin and translates it, so it matches what the Kotlin/Native
//! engine (`kotlin.text.regex`, at Kotlin 2.4.20) matches. Where the two engines differ:
//!
//! - `\d`, `\w` and `\s` are ASCII in Kotlin (`\s` is tab to carriage return, and space); Rust's are Unicode.
//! - `\b` treats a character as part of a word when it is a letter or decimal digit (Unicode, in the Basic
//!   Multilingual Plane) or `_`, and a non-spacing mark when any earlier character of the text is a letter or digit.
//! - `.` doesn't match `\n`, `\r`, U+0085, U+2028 or U+2029; Rust's only leaves out `\n`.
//! - `$` also matches before a line terminator (or `\r\n`) that ends the text.
//! - `IGNORE_CASE` compares a single letter by `lowercaseChar()`, a run of letters by `Char.equals(ignoreCase)`, and
//!   a character class by both `uppercaseChar()` and `lowercaseChar()`. Rust's `(?i)` uses case folding instead,
//!   which differs for `ſ`, `ı`, `İ`, the Kelvin sign and U+0345. So the translation never uses `(?i)`: it spells out
//!   which characters each pattern letter matches.
//!
//! Only the syntax Plexify's patterns use is supported; anything else is rejected when the pattern is built.

use std::fmt::Write;

use fancy_regex::{Captures, Regex};

/// The characters Kotlin's `\s` matches.
const SPACE: &str = r"\t\n\x0B\x0C\r ";
/// A word character for Kotlin's `\b`, other than a non-spacing mark: a letter, a decimal digit or `_`, in the BMP.
const WORD: &str = r"[[\p{L}\p{Nd}_]&&[\x{0}-\x{FFFF}]]";
/// A letter or decimal digit in the BMP: what makes a later non-spacing mark a word character.
const LETTER_OR_DIGIT: &str = r"[[\p{L}\p{Nd}]&&[\x{0}-\x{FFFF}]]";
/// A non-spacing mark in the BMP.
const MARK: &str = r"[\p{Mn}&&[\x{0}-\x{FFFF}]]";
/// The line terminators of Kotlin's `.` and `$`.
const LINE_TERMINATOR: &str = r"[\n\r\x{85}\x{2028}\x{2029}]";

fn word_before() -> String {
    format!(r"(?<={WORD})|(?<={MARK})(?<={LETTER_OR_DIGIT}[\s\S]*)")
}

fn word_after() -> String {
    format!(r"(?={WORD})|(?={MARK})(?<={LETTER_OR_DIGIT}[\s\S]*)")
}

fn word_boundary() -> String {
    let (before, after) = (word_before(), word_after());
    format!(r"(?:(?:{before})(?!{after})|(?!{before})(?:{after}))")
}

/// A match: its range in bytes of the text, and its groups.
#[derive(Debug, Clone)]
pub struct KotlinMatch<'t> {
    text: &'t str,
    groups: Vec<Option<(usize, usize)>>,
}

impl<'t> KotlinMatch<'t> {
    fn from_captures(text: &'t str, captures: &Captures<'t, str>) -> Self {
        let groups = (0..captures.len())
            .map(|i| captures.get(i).map(|m| (m.start(), m.end())))
            .collect();
        KotlinMatch { text, groups }
    }

    /// Where the match starts (Kotlin's `range.first`, in bytes here).
    pub fn start(&self) -> usize {
        self.groups[0].expect("group 0 always matches").0
    }

    /// Where the match ends (Kotlin's `range.last + 1`, in bytes here).
    pub fn end(&self) -> usize {
        self.groups[0].expect("group 0 always matches").1
    }

    /// The matched text (Kotlin's `value`).
    pub fn as_str(&self) -> &'t str {
        &self.text[self.start()..self.end()]
    }

    /// Group [index], or "" when it didn't take part in the match, as Kotlin's `groupValues[index]`.
    pub fn group(&self, index: usize) -> &'t str {
        match self.groups.get(index).copied().flatten() {
            Some((start, end)) => &self.text[start..end],
            None => "",
        }
    }
}

/// A Kotlin/Native `Regex`: see the module documentation for what the translation keeps.
#[derive(Debug)]
pub struct KotlinRegex {
    regex: Regex,
    whole: Regex,
}

impl KotlinRegex {
    /// Translates a Kotlin pattern. Panics on syntax the translation doesn't support: Plexify's patterns are
    /// constants, so a failure is a programming error, caught by the first test that uses the pattern.
    pub fn new(pattern: &str, ignore_case: bool) -> KotlinRegex {
        let translated = translate(pattern, ignore_case)
            .unwrap_or_else(|error| panic!("pattern {pattern:?}: {error}"));
        let compile = |source: &str| {
            Regex::new(source).unwrap_or_else(|error| {
                panic!("pattern {pattern:?}, translated to {source:?}: {error}")
            })
        };
        KotlinRegex {
            regex: compile(&translated),
            whole: compile(&format!(r"\A(?:{translated})\z")),
        }
    }

    /// `find(text)`.
    pub fn find<'t>(&self, text: &'t str) -> Option<KotlinMatch<'t>> {
        self.find_from(text, 0)
    }

    /// `find(text, startIndex)`: the search starts at [start], and assertions still see the text before it.
    pub fn find_from<'t>(&self, text: &'t str, start: usize) -> Option<KotlinMatch<'t>> {
        let captures = self
            .regex
            .captures_from_pos(text, start)
            .expect("no backtrack limit is reached");
        captures.map(|captures| KotlinMatch::from_captures(text, &captures))
    }

    /// `findAll(text)`.
    pub fn find_all<'t>(&self, text: &'t str) -> Vec<KotlinMatch<'t>> {
        let mut matches = Vec::new();
        let mut position = 0;
        while position <= text.len() {
            let Some(found) = self.find_from(text, position) else {
                break;
            };
            position = if found.end() > found.start() {
                found.end()
            } else {
                // An empty match: go on after the next character, as Kotlin does.
                text[found.end()..]
                    .chars()
                    .next()
                    .map_or(text.len() + 1, |c| found.end() + c.len_utf8())
            };
            matches.push(found);
        }
        matches
    }

    /// `containsMatchIn(text)`.
    pub fn contains_match_in(&self, text: &str) -> bool {
        self.regex
            .is_match(text)
            .expect("no backtrack limit is reached")
    }

    /// `matches(text)`: the whole text matches.
    pub fn matches(&self, text: &str) -> bool {
        self.whole
            .is_match(text)
            .expect("no backtrack limit is reached")
    }

    /// `text.replace(regex, replacement)`, with [replacement] taken literally.
    pub fn replace(&self, text: &str, replacement: &str) -> String {
        let mut result = String::with_capacity(text.len());
        let mut last = 0;
        for found in self.find_all(text) {
            result.push_str(&text[last..found.start()]);
            result.push_str(replacement);
            last = found.end();
        }
        result.push_str(&text[last..]);
        result
    }
}

/// A piece of a Kotlin pattern.
#[derive(Debug, Clone, PartialEq)]
enum Token {
    /// A character that stands for itself, escaped or not.
    Literal(char),
    /// Anything else, already translated, and whether Kotlin's lexer counts it as special.
    Other(String),
    /// `(`, `(?:`, `(?=`, `(?!`, `(?<=` or `(?<!`.
    Open(String),
    Close,
    Bar,
    Dollar,
}

impl Token {
    /// Whether Kotlin's `processSequence` keeps a literal before this token in its run of literals.
    fn continues_sequence(next: Option<&Token>) -> bool {
        matches!(
            next,
            None | Some(
                Token::Literal(_) | Token::Close | Token::Open(_) | Token::Bar | Token::Dollar
            )
        )
    }
}

fn translate(pattern: &str, ignore_case: bool) -> Result<String, String> {
    let tokens = tokenize(pattern, ignore_case)?;
    let in_sequence = sequence_members(&tokens);
    let mut out = String::new();
    for (index, token) in tokens.iter().enumerate() {
        match token {
            Token::Literal(c) => out.push_str(&literal(*c, ignore_case, in_sequence[index])),
            Token::Other(text) | Token::Open(text) => out.push_str(text),
            Token::Close => out.push(')'),
            Token::Bar => out.push('|'),
            Token::Dollar => {
                write!(out, r"(?=(?:\r\n|{LINE_TERMINATOR})?\z)").expect("writing to a String")
            }
        }
    }
    Ok(out)
}

/// Which literals Kotlin compiles into a `SequenceSet` (a run of literals, compared with `Char.equals(ignoreCase)`)
/// rather than a `CharSet` (one literal, compared by `lowercaseChar()`), per `Pattern.processSubExpression` and
/// `processSequence`: a run starts at a literal followed by another literal, and takes each literal whose next token
/// is a literal, the end of the pattern, a parenthesis, `|` or `$`.
fn sequence_members(tokens: &[Token]) -> Vec<bool> {
    let mut members = vec![false; tokens.len()];
    let mut index = 0;
    while index < tokens.len() {
        let starts_run = matches!(tokens[index], Token::Literal(_))
            && matches!(tokens.get(index + 1), Some(Token::Literal(_)));
        if !starts_run {
            index += 1;
            continue;
        }
        while index < tokens.len()
            && matches!(tokens[index], Token::Literal(_))
            && Token::continues_sequence(tokens.get(index + 1))
        {
            members[index] = true;
            index += 1;
        }
        // The literal that stopped the run (one followed by a quantifier or a class) is a CharSet on its own.
        index += 1;
    }
    members
}

/// The characters a pattern letter matches under `IGNORE_CASE`: by `lowercaseChar()` alone, or in a run of literals
/// by `Char.equals(ignoreCase)`, which also takes the characters whose `uppercaseChar()` is the letter's.
fn letter_variants(letter: char, in_sequence: bool) -> Vec<char> {
    let lower = letter.to_ascii_lowercase();
    let mut variants = vec![lower, letter.to_ascii_uppercase()];
    match lower {
        'i' => {
            variants.push('\u{0130}'); // İ: lowercaseChar() is i
            if in_sequence {
                variants.push('\u{0131}'); // ı: uppercaseChar() is I
            }
        }
        'k' => variants.push('\u{212A}'), // the Kelvin sign: lowercaseChar() is k
        's' if in_sequence => variants.push('\u{017F}'), // ſ: uppercaseChar() is S
        _ => {}
    }
    variants
}

fn literal(c: char, ignore_case: bool, in_sequence: bool) -> String {
    if ignore_case && c.is_ascii_alphabetic() {
        let mut class = String::from("[");
        for variant in letter_variants(c, in_sequence) {
            push_escaped(&mut class, variant);
        }
        class.push(']');
        return class;
    }
    let mut out = String::new();
    push_escaped(&mut out, c);
    out
}

fn push_escaped(out: &mut String, c: char) {
    if c.is_ascii_alphanumeric() {
        out.push(c);
    } else {
        write!(out, r"\x{{{:X}}}", c as u32).expect("writing to a String");
    }
}

fn tokenize(pattern: &str, ignore_case: bool) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\\' => {
                let (token, used) = escape(&chars, i, ignore_case)?;
                tokens.push(token);
                i += used;
            }
            '[' => {
                let (class, used) = class(&chars, i, ignore_case)?;
                tokens.push(Token::Other(class));
                i += used;
            }
            '(' => {
                let rest: String = chars[i..].iter().take(4).collect();
                let opener = ["(?<=", "(?<!", "(?:", "(?=", "(?!"]
                    .into_iter()
                    .find(|opener| rest.starts_with(opener));
                match opener {
                    Some(opener) => {
                        tokens.push(Token::Open(opener.to_string()));
                        i += opener.chars().count();
                    }
                    None if chars.get(i + 1) == Some(&'?') => {
                        return Err(format!("unsupported group at {i}"));
                    }
                    None => {
                        tokens.push(Token::Open("(".to_string()));
                        i += 1;
                    }
                }
            }
            ')' => {
                tokens.push(Token::Close);
                i += 1;
            }
            '|' => {
                tokens.push(Token::Bar);
                i += 1;
            }
            '$' => {
                tokens.push(Token::Dollar);
                i += 1;
            }
            '^' => {
                tokens.push(Token::Other(r"\A".to_string()));
                i += 1;
            }
            '.' => {
                tokens.push(Token::Other(format!(
                    "[^{}]",
                    &LINE_TERMINATOR[1..LINE_TERMINATOR.len() - 1]
                )));
                i += 1;
            }
            '*' | '+' | '?' => {
                let mut quantifier = c.to_string();
                if let Some(&next @ ('?' | '+')) = chars.get(i + 1) {
                    if next == '+' {
                        return Err(format!("possessive quantifier at {i}"));
                    }
                    quantifier.push(next);
                    i += 1;
                }
                tokens.push(Token::Other(quantifier));
                i += 1;
            }
            '{' => match bounded_quantifier(&chars, i) {
                Some(used) => {
                    let mut quantifier: String = chars[i..i + used].iter().collect();
                    let mut used = used;
                    if chars.get(i + used) == Some(&'?') {
                        quantifier.push('?');
                        used += 1;
                    }
                    tokens.push(Token::Other(quantifier));
                    i += used;
                }
                None => {
                    tokens.push(Token::Literal('{'));
                    i += 1;
                }
            },
            _ => {
                tokens.push(Token::Literal(c));
                i += 1;
            }
        }
    }
    Ok(tokens)
}

/// The length of a `{n}`, `{n,}` or `{n,m}` quantifier at [start], if there is one.
fn bounded_quantifier(chars: &[char], start: usize) -> Option<usize> {
    let close = chars[start..].iter().position(|&c| c == '}')?;
    let inside: String = chars[start + 1..start + close].iter().collect();
    let valid = !inside.is_empty()
        && inside.chars().all(|c| c.is_ascii_digit() || c == ',')
        && inside.matches(',').count() <= 1
        && !inside.starts_with(',');
    valid.then_some(close + 1)
}

/// The token an escape at [start] stands for, and how many characters it takes.
fn escape(chars: &[char], start: usize, ignore_case: bool) -> Result<(Token, usize), String> {
    let next = *chars
        .get(start + 1)
        .ok_or("pattern ends with a backslash")?;
    let token = match next {
        'd' => Token::Other("[0-9]".to_string()),
        'D' => Token::Other("[^0-9]".to_string()),
        's' => Token::Other(format!("[{SPACE}]")),
        'S' => Token::Other(format!("[^{SPACE}]")),
        'w' => Token::Other(format!("[{}]", word_class(ignore_case))),
        'b' => Token::Other(word_boundary()),
        'p' => {
            let (property, used) = property(chars, start)?;
            let class = if ignore_case {
                property_ignoring_case(&property)
            } else {
                format!(r"\p{{{property}}}")
            };
            return Ok((Token::Other(class), used));
        }
        c if c.is_ascii_alphanumeric() => {
            return Err(format!(r"unsupported escape \{c} at {start}"));
        }
        c => Token::Literal(c),
    };
    Ok((token, 2))
}

/// The members of Kotlin's `\w`, with the characters `IGNORE_CASE` adds through `uppercaseChar()`/`lowercaseChar()`.
fn word_class(ignore_case: bool) -> String {
    if ignore_case {
        r"a-zA-Z0-9_\x{131}\x{17F}\x{130}\x{212A}".to_string()
    } else {
        "a-zA-Z0-9_".to_string()
    }
}

/// `\p{L}` or `\p{N}` under `IGNORE_CASE`: Kotlin also takes a character whose `uppercaseChar()` is in the class. For
/// letters that adds U+0345 (a combining mark whose uppercase is Ι); for numbers nothing.
fn property_ignoring_case(property: &str) -> String {
    match property {
        "L" => r"[\p{L}\x{345}]".to_string(),
        other => format!(r"\p{{{other}}}"),
    }
}

/// The name of a `\p{...}` at [start] (one of `L`, `N`), and how many characters it takes.
fn property(chars: &[char], start: usize) -> Result<(String, usize), String> {
    if chars.get(start + 2) != Some(&'{') {
        return Err(format!(r"unsupported \p at {start}"));
    }
    let close = chars[start..]
        .iter()
        .position(|&c| c == '}')
        .ok_or("unclosed \\p{")?;
    let name: String = chars[start + 3..start + close].iter().collect();
    if !matches!(name.as_str(), "L" | "N") {
        return Err(format!(r"unsupported property \p{{{name}}}"));
    }
    Ok((name, close + 1))
}

/// A character class at [start], translated, and how many characters it takes.
fn class(chars: &[char], start: usize, ignore_case: bool) -> Result<(String, usize), String> {
    let mut i = start + 1;
    let negated = chars.get(i) == Some(&'^');
    if negated {
        i += 1;
    }
    // Members: single characters and ranges, and already translated pieces (\s, \d, \w, \p{..}).
    let mut ranges: Vec<(char, char)> = Vec::new();
    let mut pieces: Vec<String> = Vec::new();
    let mut letters_or_properties = false;
    while i < chars.len() && chars[i] != ']' {
        let (member, used) = match chars[i] {
            '\\' => {
                let next = *chars.get(i + 1).ok_or("class ends with a backslash")?;
                match next {
                    'd' => {
                        pieces.push("0-9".to_string());
                        i += 2;
                        continue;
                    }
                    's' => {
                        pieces.push(SPACE.to_string());
                        i += 2;
                        continue;
                    }
                    'w' => {
                        letters_or_properties = true;
                        pieces.push(word_class(ignore_case));
                        i += 2;
                        continue;
                    }
                    'p' => {
                        let (property, used) = property(chars, i)?;
                        letters_or_properties = true;
                        pieces.push(if ignore_case && property == "L" {
                            r"\p{L}\x{345}".to_string()
                        } else {
                            format!(r"\p{{{property}}}")
                        });
                        i += used;
                        continue;
                    }
                    c if c.is_ascii_alphanumeric() => {
                        return Err(format!(r"unsupported escape \{c} in a class at {i}"));
                    }
                    c => (c, 2),
                }
            }
            '[' => return Err(format!("nested class at {i}")),
            c => (c, 1),
        };
        i += used;
        // A range: "a-z", unless the hyphen closes the class.
        if chars.get(i) == Some(&'-') && chars.get(i + 1).is_some_and(|&c| c != ']') {
            let (end, used) = match chars[i + 1] {
                '\\' => (*chars.get(i + 2).ok_or("class ends with a backslash")?, 3),
                c => (c, 2),
            };
            if end.is_ascii_alphanumeric() && chars[i + 1] == '\\' {
                return Err(format!("unsupported escape in a range at {i}"));
            }
            ranges.push((member, end));
            i += used;
        } else {
            ranges.push((member, member));
        }
    }
    if i >= chars.len() {
        return Err(format!("unclosed class at {start}"));
    }
    let has_letters = ranges
        .iter()
        .any(|&(from, to)| (from..=to).any(|c| c.is_ascii_alphabetic()));
    if negated && ignore_case && (has_letters || letters_or_properties) {
        return Err(format!(
            "negated class with letters under IGNORE_CASE at {start}"
        ));
    }
    if ignore_case {
        // Kotlin takes a character when its uppercaseChar() or lowercaseChar() is in the class.
        let mut extra = Vec::new();
        for &(from, to) in &ranges {
            for c in (from..=to).filter(char::is_ascii_alphabetic) {
                let other = if c.is_ascii_lowercase() {
                    c.to_ascii_uppercase()
                } else {
                    c.to_ascii_lowercase()
                };
                extra.push((other, other));
                match c {
                    'I' => extra.push(('\u{0131}', '\u{0131}')),
                    'S' => extra.push(('\u{017F}', '\u{017F}')),
                    'i' => extra.push(('\u{0130}', '\u{0130}')),
                    'k' => extra.push(('\u{212A}', '\u{212A}')),
                    _ => {}
                }
            }
        }
        ranges.extend(extra);
    }
    let mut out = String::from(if negated { "[^" } else { "[" });
    for (from, to) in ranges {
        push_escaped(&mut out, from);
        if to != from {
            out.push('-');
            push_escaped(&mut out, to);
        }
    }
    for piece in pieces {
        out.push_str(&piece);
    }
    out.push(']');
    Ok((out, i + 1 - start))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(pattern: &str, ignore_case: bool, text: &str) -> Option<String> {
        KotlinRegex::new(pattern, ignore_case)
            .find(text)
            .map(|m| m.as_str().to_string())
    }

    #[test]
    fn character_classes_are_ascii() {
        assert_eq!(found(r"\d+", false, "x\u{0662}12"), Some("12".to_string()));
        assert_eq!(found(r"\w+", false, "жab"), Some("ab".to_string()));
        assert_eq!(
            found(r"a\sb", false, "a\u{3000}b a b"),
            Some("a b".to_string())
        );
        assert_eq!(
            found(r"[._\s]x", false, "\u{3000}x _x"),
            Some("_x".to_string())
        );
        assert_eq!(
            found(r"\S+", false, "\u{3000}"),
            Some("\u{3000}".to_string())
        );
    }

    #[test]
    fn word_boundary_follows_kotlin() {
        let year = r"\b(19\d{2}|20\d{2})\b";
        assert_eq!(
            found(year, false, "Матрица1999"),
            None,
            "a Cyrillic letter is a word character"
        );
        assert_eq!(
            found(year, false, "Movie_1999"),
            None,
            "_ is a word character"
        );
        assert_eq!(found(year, false, "Movie 1999"), Some("1999".to_string()));
        assert_eq!(
            found(year, false, "\u{1D538}1999"),
            Some("1999".to_string()),
            "a letter outside the BMP is none"
        );
        assert_eq!(
            found(r"\b720p", false, "Film 1999 \u{0301}720p"),
            None,
            "a mark after an earlier letter is a word character"
        );
        assert_eq!(
            found(r"\b720p", false, "\u{0301}720p"),
            Some("720p".to_string()),
            "a mark with no letter before it is none"
        );
        assert_eq!(
            found(r"\b1999", false, "\u{0662}1999"),
            None,
            "an Arabic-Indic digit is a word character"
        );
    }

    #[test]
    fn dot_and_dollar_follow_kotlin() {
        assert_eq!(found("a.b", false, "a\rb"), None);
        assert_eq!(found("a.b", false, "a\u{0085}b"), None);
        assert_eq!(found("a.b", false, "axb"), Some("axb".to_string()));
        assert_eq!(found("a$", false, "a\u{2028}"), Some("a".to_string()));
        assert_eq!(found("a$", false, "a\r\n"), Some("a".to_string()));
        assert_eq!(found("a$", false, "a\n\n"), None);
        assert!(
            !KotlinRegex::new("a$", false).matches("a\n"),
            "matches() needs the whole text"
        );
    }

    #[test]
    fn ignore_case_follows_kotlin() {
        // A run of literals: Char.equals(ignoreCase)
        assert_eq!(
            found("season", true, "Sea\u{017F}on"),
            Some("Sea\u{017F}on".to_string())
        );
        assert_eq!(
            found("dovi", true, "DoV\u{0131}"),
            Some("DoV\u{0131}".to_string())
        );
        // A single literal: lowercaseChar()
        assert_eq!(found(r"(?:Season|S)(\d)", true, "\u{017F}2"), None);
        assert_eq!(
            found(r"(?:Season|S)(\d)", true, "s2"),
            Some("s2".to_string())
        );
        assert_eq!(
            found(r"I(\d)", true, "\u{0130}2"),
            Some("\u{0130}2".to_string())
        );
        assert_eq!(found(r"I(\d)", true, "\u{0131}2"), None);
        // A character class: uppercaseChar() or lowercaseChar()
        assert_eq!(
            found(r"[A-Za-z]", true, "\u{0131}"),
            Some("\u{0131}".to_string())
        );
        assert_eq!(
            found(r"[A-Za-z]", true, "\u{0130}"),
            Some("\u{0130}".to_string())
        );
        assert_eq!(found(r"\w", true, "\u{212A}"), Some("\u{212A}".to_string()));
        assert_eq!(
            found(r"[\p{L}]", true, "\u{0345}"),
            Some("\u{0345}".to_string())
        );
        assert_eq!(found(r"[\p{L}]", false, "\u{0345}"), None);
    }

    #[test]
    fn literal_runs_are_split_like_kotlin() {
        let tokens = tokenize(r"Season\s+(\d)|S(\d)|ab", false).unwrap();
        let members = sequence_members(&tokens);
        let letters: String = tokens
            .iter()
            .zip(&members)
            .map(|(token, &member)| match token {
                Token::Literal(c) if member => c.to_ascii_uppercase(),
                Token::Literal(c) => *c,
                _ => '_',
            })
            .collect();
        // "Seaso" is a run, the "n" before \s+ stands alone, the lone S before a group too, and "ab" is a run.
        assert_eq!(letters, "SEASOn______S____AB");
    }

    #[test]
    fn find_from_sees_the_text_before() {
        let regex = KotlinRegex::new(r"\b(x264)\b", true);
        assert!(
            regex.find_from("ax264", 1).is_none(),
            "the letter before the start still blocks \\b"
        );
        assert_eq!(regex.find_from("a x264", 1).map(|m| m.start()), Some(2));
    }

    #[test]
    fn groups_and_replace_follow_kotlin() {
        let regex = KotlinRegex::new(r"(a)|(b)", false);
        let m = regex.find("b").unwrap();
        assert_eq!((m.group(1), m.group(2)), ("", "b"));
        assert_eq!(
            KotlinRegex::new(r"\s+", false).replace("a  b\tc", " "),
            "a b c"
        );
        assert_eq!(
            KotlinRegex::new(r"\d+", false)
                .find_all("a1b22")
                .iter()
                .map(KotlinMatch::as_str)
                .collect::<Vec<_>>(),
            ["1", "22"]
        );
    }

    #[test]
    fn unsupported_syntax_is_rejected() {
        assert!(translate(r"\B", false).is_err());
        assert!(translate(r"(?i)a", false).is_err());
        assert!(translate(r"[^a]", true).is_err());
        assert!(translate(r"\p{Lu}", false).is_err());
    }
}
