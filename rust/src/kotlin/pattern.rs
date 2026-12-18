//! Kotlin/Native's `Regex`, on top of `fancy-regex`.
//!
//! [`KotlinRegex::new`] takes a pattern written for Kotlin and translates it, so it matches what the Kotlin/Native
//! engine (`kotlin.text.regex`, at Kotlin 2.4.20) matches, on Kotlin's own Unicode data ([`unicode`]). Where the two
//! engines differ:
//!
//! - `\d`, `\w` and `\s` are ASCII in Kotlin (`\s` is tab to carriage return, and space); Rust's are Unicode.
//! - `\b` treats a character as part of a word when it is a letter or decimal digit (in the Basic Multilingual Plane)
//!   or `_`, and a non-spacing mark when any earlier character of the text is a letter or digit.
//! - `\p{L}` and `\p{N}` judge a character outside the BMP by its low 16 bits: U+1D11E counts as a letter because
//!   U+D11E is one.
//! - `.` doesn't match `\n`, `\r`, U+0085, U+2028 or U+2029; Rust's only leaves out `\n`.
//! - `$` also matches before a line terminator (or `\r\n`) that ends the text.
//! - `IGNORE_CASE` has three rules, none of them Rust's case folding: a single literal matches a character with the
//!   same `lowercaseChar()`; a run of literals compares each character with `Char.equals(ignoreCase = true)`; a
//!   character class takes a character when its `uppercaseChar()` or its `lowercaseChar()` is in the class. An
//!   alternative that is one literal followed by `|` starts such a class, which also takes each following alternative
//!   that is one literal (`(?:S|x|Season)`, but not the `S` of `(?:Season|S)`). So the translation never uses `(?i)`:
//!   it spells out which characters match.
//!
//! The translation supports the syntax Plexify's patterns use: literals, escapes of punctuation, `\d \D \s \S \w \b`,
//! `\p{L}`, `\p{N}`, classes with ranges, `[^…]`, groups (capturing, `(?:`, lookaround), greedy and lazy quantifiers,
//! `|`, `^` and `$`. It rejects anything else, class members outside the BMP, and the cases it can't reproduce: under
//! `IGNORE_CASE`, a single literal whose two rules disagree where Kotlin searches for it by `Char.equals` instead of
//! testing it by `lowercaseChar()`: first in the pattern, right after a greedy `.*` or `.+`, or first in an
//! alternative of a lookbehind.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;
use std::sync::{LazyLock, Mutex};

use fancy_regex::{Captures, Regex, RegexBuilder};

use super::unicode;

/// The characters Kotlin's `\s` matches.
const SPACE: [(u32, u32); 2] = [(0x09, 0x0D), (0x20, 0x20)];
const DIGIT: [(u32, u32); 1] = [(0x30, 0x39)];
const WORD: [(u32, u32); 4] = [(0x30, 0x39), (0x41, 0x5A), (0x5F, 0x5F), (0x61, 0x7A)];
/// The line terminators of Kotlin's `.` and `$`.
const LINE_TERMINATOR: &str = r"\n\r\x{85}\x{2028}\x{2029}";

fn is_letter_category(category: &str) -> bool {
    matches!(category, "Lu" | "Ll" | "Lt" | "Lm" | "Lo")
}

fn is_number_category(category: &str) -> bool {
    matches!(category, "Nd" | "Nl" | "No")
}

/// A word character for Kotlin's `\b`, other than a non-spacing mark: a BMP letter or decimal digit, or `_`.
static BOUNDARY_WORD: LazyLock<String> = LazyLock::new(|| {
    class_string(
        &unicode::bmp_ranges(|c, cat| c == '_' || is_letter_category(cat) || cat == "Nd"),
        false,
    )
});
/// A BMP letter or decimal digit: what makes a later non-spacing mark a word character.
static BOUNDARY_LETTER_OR_DIGIT: LazyLock<String> = LazyLock::new(|| {
    class_string(
        &unicode::bmp_ranges(|_, cat| is_letter_category(cat) || cat == "Nd"),
        false,
    )
});
/// A BMP non-spacing mark.
static BOUNDARY_MARK: LazyLock<String> =
    LazyLock::new(|| class_string(&unicode::bmp_ranges(|_, cat| cat == "Mn"), false));

static WORD_BOUNDARY: LazyLock<String> = LazyLock::new(|| {
    let (word, letter_or_digit, mark) =
        (&*BOUNDARY_WORD, &*BOUNDARY_LETTER_OR_DIGIT, &*BOUNDARY_MARK);
    let before = format!(r"(?<={word})|(?<={mark})(?<={letter_or_digit}[\s\S]*)");
    let after = format!(r"(?={word})|(?={mark})(?<={letter_or_digit}[\s\S]*)");
    format!(r"(?:(?:{before})(?!{after})|(?!{before})(?:{after}))")
});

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

/// Room for the large classes `\p{L}` and `\p{N}` become (every plane holds a copy of the BMP's).
const SIZE_LIMIT: usize = 64 << 20;

impl KotlinRegex {
    /// Translates a Kotlin pattern. Panics on syntax the translation doesn't support: Plexify's patterns are
    /// constants, so a failure is a programming error, caught by the first test that uses the pattern.
    pub fn new(pattern: &str, ignore_case: bool) -> KotlinRegex {
        let translated = translate(pattern, ignore_case)
            .unwrap_or_else(|error| panic!("pattern {pattern:?}: {error}"));
        let compile = |source: &str| {
            RegexBuilder::new(source)
                .delegate_size_limit(SIZE_LIMIT)
                .build()
                .unwrap_or_else(|error| panic!("pattern {pattern:?}, translated: {error}"))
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

    /// `findAll(text)`. After an empty match the search goes on after the next character; Kotlin goes on after the
    /// next UTF-16 unit, which differs only before a character outside the BMP (none of Plexify's patterns can match
    /// empty).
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

    /// `text.replace(regex) { transform(it) }`: each match replaced by what [transform] makes of it.
    pub fn replace_with(
        &self,
        text: &str,
        mut transform: impl FnMut(&KotlinMatch<'_>) -> String,
    ) -> String {
        let mut result = String::with_capacity(text.len());
        let mut last = 0;
        for found in self.find_all(text) {
            result.push_str(&text[last..found.start()]);
            result.push_str(&transform(&found));
            last = found.end();
        }
        result.push_str(&text[last..]);
        result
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

/// How Kotlin compiles a literal: in a run of literals (`SequenceSet`), alone (`CharSet`), or as a member of a class
/// built from single literals separated by `|` (`processAlternations`).
#[derive(Debug, Clone, Copy, PartialEq)]
enum LiteralKind {
    Run,
    Single,
    Alternation,
}

/// What a class holds besides single characters and ranges.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Predefined {
    Space,
    Digit,
    Word,
    Letter,
    Number,
}

/// A character class: `[…]`, a predefined class (`\s`, `\D`, `\p{L}`…) or a single literal under `IGNORE_CASE`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
struct ClassSpec {
    negated: bool,
    ranges: Vec<(u32, u32)>,
    predefined: Vec<Predefined>,
}

/// A piece of a Kotlin pattern.
#[derive(Debug, Clone, PartialEq)]
enum Token {
    /// A character that stands for itself, escaped or not.
    Literal(char),
    Class(ClassSpec),
    /// `.`
    Dot,
    /// Anything else, already translated.
    Other(String),
    /// `(`, `(?:`, `(?=`, `(?!`, `(?<=` or `(?<!`.
    Open(String),
    Close,
    Bar,
    Dollar,
}

fn translate(pattern: &str, ignore_case: bool) -> Result<String, String> {
    let tokens = tokenize(pattern)?;
    let kinds = literal_kinds(&tokens);
    if ignore_case {
        for (index, (token, kind)) in tokens.iter().zip(&kinds).enumerate() {
            if let (Token::Literal(c), Some(LiteralKind::Single)) = (token, kind)
                && searched_by_equals(&tokens, index)
                && run_variants(*c) != single_variants(*c)
            {
                return Err(format!(
                    "under IGNORE_CASE, Kotlin searches for the {c:?} at {index} by Char.equals but matches it by \
                     lowercaseChar()"
                ));
            }
        }
    }
    let mut out = String::new();
    for (token, kind) in tokens.iter().zip(&kinds) {
        match token {
            Token::Literal(c) => out.push_str(&literal(
                *c,
                ignore_case,
                kind.expect("a literal has a kind"),
            )),
            Token::Class(spec) => out.push_str(&compile_class(spec, ignore_case)),
            Token::Other(text) | Token::Open(text) => out.push_str(text),
            Token::Dot => write!(out, "[^{LINE_TERMINATOR}]").expect("writing to a String"),
            Token::Close => out.push(')'),
            Token::Bar => out.push('|'),
            Token::Dollar => {
                write!(out, r"(?=(?:\r\n|[{LINE_TERMINATOR}])?\z)").expect("writing to a String")
            }
        }
    }
    Ok(out)
}

/// Whether Kotlin finds the node at [index] with its `find`/`findBack`, which for a single literal compares by
/// `Char.equals(ignoreCase)` (`indexOf`/`lastIndexOf`) instead of its own `lowercaseChar()` rule: when it starts the
/// pattern, follows a greedy `.*` or `.+` (`DotQuantifierSet`), or starts an alternative of a lookbehind
/// (`LookBehindSetBase`).
fn searched_by_equals(tokens: &[Token], index: usize) -> bool {
    let greedy_dot = index >= 2
        && tokens[index - 2] == Token::Dot
        && matches!(&tokens[index - 1], Token::Other(quantifier) if quantifier == "*" || quantifier == "+");
    let lookbehind_start = index >= 1
        && match &tokens[index - 1] {
            Token::Open(opener) => is_lookbehind(opener),
            // A later alternative of a lookbehind: Kotlin searches each alternative backwards.
            Token::Bar => innermost_group(tokens, index - 1).is_some_and(is_lookbehind),
            _ => false,
        };
    index == 0 || greedy_dot || lookbehind_start
}

fn is_lookbehind(opener: &str) -> bool {
    opener.starts_with("(?<")
}

/// The opener of the innermost group that holds the token at [index], if any.
fn innermost_group(tokens: &[Token], index: usize) -> Option<&str> {
    let mut open: Vec<&str> = Vec::new();
    for token in &tokens[..index] {
        match token {
            Token::Open(opener) => open.push(opener),
            Token::Close => {
                open.pop();
            }
            _ => {}
        }
    }
    open.last().copied()
}

/// Whether Kotlin's lexer counts a token as a literal ("letter" in its sources).
fn is_literal(token: Option<&Token>) -> bool {
    matches!(token, Some(Token::Literal(_)))
}

/// How Kotlin compiles each literal, per `Pattern.processExpression`, `processAlternations`, `processSubExpression`
/// and `processSequence`:
/// - At the start of an alternative, a literal followed by `|` starts a class of single literals: it takes each
///   literal followed by `|`, `)` or the end of the pattern.
/// - Otherwise a literal followed by another literal starts a run, which takes each literal whose next token is a
///   literal, the end of the pattern, a parenthesis, `|` or `$`.
/// - Any other literal stands alone.
fn literal_kinds(tokens: &[Token]) -> Vec<Option<LiteralKind>> {
    let mut kinds: Vec<Option<LiteralKind>> = tokens
        .iter()
        .map(|token| matches!(token, Token::Literal(_)).then_some(LiteralKind::Single))
        .collect();
    let mut index = 0;
    while index < tokens.len() {
        let alternative_start =
            index == 0 || matches!(tokens[index - 1], Token::Open(_) | Token::Bar);
        if alternative_start
            && is_literal(tokens.get(index))
            && tokens.get(index + 1) == Some(&Token::Bar)
        {
            while is_literal(tokens.get(index))
                && matches!(
                    tokens.get(index + 1),
                    None | Some(Token::Bar | Token::Close)
                )
            {
                kinds[index] = Some(LiteralKind::Alternation);
                index += 1;
                if tokens.get(index) == Some(&Token::Bar) {
                    index += 1;
                }
            }
            continue;
        }
        if is_literal(tokens.get(index)) && is_literal(tokens.get(index + 1)) {
            while is_literal(tokens.get(index))
                && matches!(
                    tokens.get(index + 1),
                    None | Some(
                        Token::Literal(_)
                            | Token::Close
                            | Token::Open(_)
                            | Token::Bar
                            | Token::Dollar
                    )
                )
            {
                kinds[index] = Some(LiteralKind::Run);
                index += 1;
            }
            // The literal that stopped the run (one followed by a quantifier or a class) stands alone.
        }
        index += 1;
    }
    kinds
}

fn bmp(code: u16) -> Option<char> {
    char::from_u32(u32::from(code))
}

fn code(c: char) -> Option<u16> {
    u16::try_from(u32::from(c)).ok()
}

/// The chars a literal alone matches under `IGNORE_CASE`: the same `lowercaseChar()` (`CharSet`).
fn single_variants(c: char) -> BTreeSet<char> {
    let Some(code) = code(c) else {
        return BTreeSet::from([c]);
    };
    let tables = unicode::case_tables();
    let lower = tables.lower[usize::from(code)];
    tables
        .by_lower
        .get(&lower)
        .into_iter()
        .flatten()
        .filter_map(|&variant| bmp(variant))
        .collect()
}

/// The chars a literal in a run matches under `IGNORE_CASE`: `Char.equals(ignoreCase = true)`, which is equality, the
/// same `uppercaseChar()`, or the same `uppercaseChar().lowercaseChar()` (`SequenceSet`).
fn run_variants(c: char) -> BTreeSet<char> {
    let Some(code) = code(c) else {
        return BTreeSet::from([c]);
    };
    let tables = unicode::case_tables();
    let upper = tables.upper[usize::from(code)];
    let lower_of_upper = tables.lower[usize::from(upper)];
    let mut variants = BTreeSet::from([c]);
    for group in [
        tables.by_upper.get(&upper),
        tables.by_lower_of_upper.get(&lower_of_upper),
    ]
    .into_iter()
    .flatten()
    {
        variants.extend(group.iter().filter_map(|&variant| bmp(variant)));
    }
    variants
}

fn literal(c: char, ignore_case: bool, kind: LiteralKind) -> String {
    if !ignore_case {
        return escaped(c);
    }
    let variants = match kind {
        LiteralKind::Run => run_variants(c),
        LiteralKind::Single => single_variants(c),
        LiteralKind::Alternation => {
            return compile_class(
                &ClassSpec {
                    ranges: vec![(u32::from(c), u32::from(c))],
                    ..ClassSpec::default()
                },
                true,
            );
        }
    };
    if variants.len() == 1 {
        return escaped(c);
    }
    let ranges: Vec<(u32, u32)> = variants
        .into_iter()
        .map(|variant| (u32::from(variant), u32::from(variant)))
        .collect();
    class_string(&ranges, false)
}

fn escaped(c: char) -> String {
    let mut out = String::new();
    push_escaped(&mut out, u32::from(c));
    out
}

fn push_escaped(out: &mut String, code: u32) {
    match char::from_u32(code) {
        Some(c) if c.is_ascii_alphanumeric() => out.push(c),
        _ => write!(out, r"\x{{{code:X}}}").expect("writing to a String"),
    }
}

/// A Rust class of the given code point ranges (which may be unsorted and overlap); surrogates are left out.
fn class_string(ranges: &[(u32, u32)], negated: bool) -> String {
    let merged = merge(
        ranges
            .iter()
            .flat_map(|&(first, last)| without_surrogates(first, last))
            .collect(),
    );
    if merged.is_empty() {
        return if negated {
            r"[\x{0}-\x{10FFFF}]".to_string()
        } else {
            r"[^\x{0}-\x{10FFFF}]".to_string()
        };
    }
    let mut out = String::from(if negated { "[^" } else { "[" });
    for (first, last) in merged {
        push_escaped(&mut out, first);
        if last != first {
            out.push('-');
            push_escaped(&mut out, last);
        }
    }
    out.push(']');
    out
}

fn without_surrogates(first: u32, last: u32) -> Vec<(u32, u32)> {
    let mut parts = Vec::new();
    if first < 0xD800 {
        parts.push((first, last.min(0xD7FF)));
    }
    if last > 0xDFFF {
        parts.push((first.max(0xE000), last));
    }
    parts.retain(|&(a, b)| a <= b);
    parts
}

fn merge(mut ranges: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    ranges.sort_unstable();
    let mut merged: Vec<(u32, u32)> = Vec::new();
    for (first, last) in ranges {
        match merged.last_mut() {
            Some((_, end)) if first <= end.saturating_add(1) => *end = (*end).max(last),
            _ => merged.push((first, last)),
        }
    }
    merged
}

/// A class as Kotlin compiles it. Kotlin's `CharClass` holds the BMP part: the listed chars (under `IGNORE_CASE`, an
/// ASCII letter in both cases and any char above U+0080 as `uppercaseChar().lowercaseChar()`) and the predefined
/// classes. It takes a char when the class holds it, or under `IGNORE_CASE` when it holds its `uppercaseChar()` or
/// its `lowercaseChar()`. A char outside the BMP is two UTF-16 chars: a negated class takes both, a class of
/// categories takes it when the category of its low 16 bits is in the class (`SupplementaryRangeSet`), and any other
/// class doesn't take it.
fn compile_class(spec: &ClassSpec, ignore_case: bool) -> String {
    let key = (spec.clone(), ignore_case);
    if let Some(compiled) = CLASS_CACHE
        .lock()
        .expect("the cache is never poisoned")
        .get(&key)
    {
        return compiled.clone();
    }
    let compiled = compile_class_uncached(spec, ignore_case);
    CLASS_CACHE
        .lock()
        .expect("the cache is never poisoned")
        .insert(key, compiled.clone());
    compiled
}

/// Compiled classes: `\s`, `\d` and the like recur in many patterns, and each takes a scan of the BMP.
static CLASS_CACHE: LazyLock<Mutex<HashMap<(ClassSpec, bool), String>>> =
    LazyLock::new(Mutex::default);

fn compile_class_uncached(spec: &ClassSpec, ignore_case: bool) -> String {
    let tables = unicode::case_tables();
    let mut held = vec![false; 0x10000];
    for &(first, last) in &spec.ranges {
        for code in first as usize..=(last as usize).min(0xFFFF) {
            match u8::try_from(code) {
                Ok(ascii) if ignore_case && ascii.is_ascii_alphabetic() => {
                    held[usize::from(ascii.to_ascii_lowercase())] = true;
                    held[usize::from(ascii.to_ascii_uppercase())] = true;
                }
                _ if ignore_case && code > 0x80 => {
                    held[usize::from(tables.lower[usize::from(tables.upper[code])])] = true
                }
                _ => held[code] = true,
            }
        }
    }
    let mut category_ranges = Vec::new();
    for predefined in &spec.predefined {
        let ranges = match predefined {
            Predefined::Space => SPACE.to_vec(),
            Predefined::Digit => DIGIT.to_vec(),
            Predefined::Word => WORD.to_vec(),
            Predefined::Letter => unicode::bmp_ranges(|_, category| is_letter_category(category)),
            Predefined::Number => unicode::bmp_ranges(|_, category| is_number_category(category)),
        };
        if matches!(predefined, Predefined::Letter | Predefined::Number) {
            category_ranges.extend(ranges.iter().copied());
        }
        for (first, last) in ranges {
            for code in first..=last {
                held[code as usize] = true;
            }
        }
    }
    let accepts = |code: usize| {
        let contains = |code: usize| held[code] != spec.negated;
        if ignore_case {
            contains(usize::from(tables.upper[code])) || contains(usize::from(tables.lower[code]))
        } else {
            contains(code)
        }
    };
    let mut ranges: Vec<(u32, u32)> = Vec::new();
    for code in 0..0x10000u32 {
        if accepts(code as usize) {
            ranges.push((code, code));
        }
    }
    if spec.negated {
        ranges.push((0x10000, 0x10FFFF));
    }
    for plane in 1..=16u32 {
        ranges.extend(
            category_ranges
                .iter()
                .map(|&(first, last)| (first + (plane << 16), last + (plane << 16))),
        );
    }
    class_string(&ranges, false)
}

fn tokenize(pattern: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\\' => {
                let (token, used) = escape(&chars, i)?;
                tokens.push(token);
                i += used;
            }
            '[' => {
                let (class, used) = class(&chars, i)?;
                tokens.push(Token::Class(class));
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
                tokens.push(Token::Dot);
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

fn predefined_class(predefined: Predefined, negated: bool) -> Token {
    Token::Class(ClassSpec {
        negated,
        ranges: Vec::new(),
        predefined: vec![predefined],
    })
}

/// The token an escape at [start] stands for, and how many characters it takes.
fn escape(chars: &[char], start: usize) -> Result<(Token, usize), String> {
    let next = *chars
        .get(start + 1)
        .ok_or("pattern ends with a backslash")?;
    let token = match next {
        'd' => predefined_class(Predefined::Digit, false),
        'D' => predefined_class(Predefined::Digit, true),
        's' => predefined_class(Predefined::Space, false),
        'S' => predefined_class(Predefined::Space, true),
        'w' => predefined_class(Predefined::Word, false),
        'b' => Token::Other(WORD_BOUNDARY.clone()),
        'p' => {
            let (property, used) = property(chars, start)?;
            return Ok((predefined_class(property, false), used));
        }
        'u' => {
            let (c, used) = unicode_escape(chars, start)?;
            return Ok((Token::Literal(c), used));
        }
        c if c.is_ascii_alphanumeric() => {
            return Err(format!(r"unsupported escape \{c} at {start}"));
        }
        c => Token::Literal(c),
    };
    Ok((token, 2))
}

/// The char a `\uXXXX` escape at [start] stands for, and how many characters it takes.
fn unicode_escape(chars: &[char], start: usize) -> Result<(char, usize), String> {
    let hex: String = chars
        .get(start + 2..start + 6)
        .ok_or("a short \\u escape")?
        .iter()
        .collect();
    let code = u32::from_str_radix(&hex, 16).map_err(|_| format!(r"bad \u escape at {start}"))?;
    let c = char::from_u32(code).ok_or_else(|| format!(r"\u escape of a surrogate at {start}"))?;
    Ok((c, 6))
}

/// The `\p{...}` at [start] (`L` or `N`), and how many characters it takes.
fn property(chars: &[char], start: usize) -> Result<(Predefined, usize), String> {
    if chars.get(start + 2) != Some(&'{') {
        return Err(format!(r"unsupported \p at {start}"));
    }
    let close = chars[start..]
        .iter()
        .position(|&c| c == '}')
        .ok_or("unclosed \\p{")?;
    let name: String = chars[start + 3..start + close].iter().collect();
    let property = match name.as_str() {
        "L" => Predefined::Letter,
        "N" => Predefined::Number,
        _ => return Err(format!(r"unsupported property \p{{{name}}}")),
    };
    Ok((property, close + 1))
}

/// Adds [member] to [spec], as a range when a hyphen and an end follow it at [i] ("a-z", unless the hyphen closes the
/// class), and moves [i] past them.
fn push_member(
    spec: &mut ClassSpec,
    member: char,
    chars: &[char],
    i: &mut usize,
) -> Result<(), String> {
    if chars.get(*i) == Some(&'-') && chars.get(*i + 1).is_some_and(|&c| c != ']') {
        let (end, used) = match chars[*i + 1] {
            '\\' if chars.get(*i + 2) == Some(&'u') => {
                unicode_escape(chars, *i + 1).map(|(c, used)| (c, used + 1))?
            }
            '\\' => {
                let escaped = *chars.get(*i + 2).ok_or("class ends with a backslash")?;
                if escaped.is_ascii_alphanumeric() {
                    return Err(format!("unsupported escape in a range at {i}"));
                }
                (escaped, 3)
            }
            c => (c, 2),
        };
        spec.ranges.push((u32::from(member), u32::from(end)));
        *i += used;
    } else {
        spec.ranges.push((u32::from(member), u32::from(member)));
    }
    Ok(())
}

/// A character class at [start], and how many characters it takes.
fn class(chars: &[char], start: usize) -> Result<(ClassSpec, usize), String> {
    let mut spec = ClassSpec::default();
    let mut i = start + 1;
    if chars.get(i) == Some(&'^') {
        spec.negated = true;
        i += 1;
    }
    while i < chars.len() && chars[i] != ']' {
        let (member, used) = match chars[i] {
            '\\' => {
                let next = *chars.get(i + 1).ok_or("class ends with a backslash")?;
                let predefined = match next {
                    'd' => Some(Predefined::Digit),
                    's' => Some(Predefined::Space),
                    'w' => Some(Predefined::Word),
                    'p' => {
                        let (property, used) = property(chars, i)?;
                        spec.predefined.push(property);
                        i += used;
                        continue;
                    }
                    'u' => {
                        let (c, used) = unicode_escape(chars, i)?;
                        i += used;
                        push_member(&mut spec, c, chars, &mut i)?;
                        continue;
                    }
                    c if c.is_ascii_alphanumeric() => {
                        return Err(format!(r"unsupported escape \{c} in a class at {i}"));
                    }
                    _ => None,
                };
                if let Some(predefined) = predefined {
                    spec.predefined.push(predefined);
                    i += 2;
                    continue;
                }
                (next, 2)
            }
            '[' => return Err(format!("nested class at {i}")),
            c => (c, 1),
        };
        i += used;
        push_member(&mut spec, member, chars, &mut i)?;
    }
    if i >= chars.len() {
        return Err(format!("unclosed class at {start}"));
    }
    if spec.ranges.iter().any(|&(_, last)| last > 0xFFFF) {
        return Err(format!("class member outside the BMP at {start}"));
    }
    if spec.negated
        && spec
            .predefined
            .iter()
            .any(|p| matches!(p, Predefined::Letter | Predefined::Number))
    {
        return Err(format!("negated class of categories at {start}"));
    }
    Ok((spec, i + 1 - start))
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
        assert_eq!(
            found(r"[^\[\]]+", false, "\u{1D538}a]"),
            Some("\u{1D538}a".to_string())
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
        assert_eq!(
            found(r"\b1080p", false, "\u{0C3C}1080p"),
            Some("1080p".to_string()),
            "U+0C3C is no mark in Unicode 13"
        );
    }

    #[test]
    fn categories_follow_kotlin() {
        assert_eq!(
            found(r"\p{L}", false, "\u{2C2F}"),
            None,
            "U+2C2F is a letter only since Unicode 14"
        );
        assert_eq!(
            found(r"\p{L}", false, "\u{1D11E}"),
            Some("\u{1D11E}".to_string()),
            "U+D11E is a letter"
        );
        assert_eq!(
            found(r"\p{L}", false, "\u{2000B}"),
            None,
            "U+000B is a control"
        );
        assert_eq!(
            found(r"[\p{L}\p{N}]", false, "\u{1D11E}"),
            Some("\u{1D11E}".to_string())
        );
        assert_eq!(
            found(r"[\p{L}]", true, "\u{0345}"),
            Some("\u{0345}".to_string()),
            "its uppercase is a letter"
        );
        assert_eq!(found(r"[\p{L}]", false, "\u{0345}"), None);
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
        assert_eq!(
            found("жж", true, "ЖЖ"),
            Some("ЖЖ".to_string()),
            "non-ASCII letters too"
        );
        // A single literal: lowercaseChar()
        assert_eq!(found(r"(?:Season|S)(\d)", true, "\u{017F}2"), None);
        assert_eq!(
            found(r"(?:Season|S)(\d)", true, "s2"),
            Some("s2".to_string())
        );
        assert_eq!(
            found(r"\sI(\d)", true, " \u{0130}2"),
            Some(" \u{0130}2".to_string())
        );
        assert_eq!(found(r"\sI(\d)", true, " \u{0131}2"), None);
        assert_eq!(found(r"\sж", true, " Ж"), Some(" Ж".to_string()));
        // A class: uppercaseChar() or lowercaseChar(), for both cases of a letter
        for (class, text) in [
            ("[a-z]", "\u{0131}"),
            ("[a-z]", "\u{017F}"),
            ("[A-Z]", "\u{0130}"),
            ("[A-Z]", "\u{212A}"),
        ] {
            assert_eq!(
                found(class, true, text),
                Some(text.to_string()),
                "{class} on {text}"
            );
        }
        assert_eq!(found(r"\w", true, "\u{212A}"), Some("\u{212A}".to_string()));
        // Single literals separated by | are a class
        assert_eq!(
            found(r"(?:I|x)1", true, "\u{0131}1"),
            Some("\u{0131}1".to_string())
        );
        assert_eq!(
            found(r"(?:Season|I)1", true, "\u{0131}1"),
            None,
            "an I that ends the alternatives stands alone"
        );
    }

    #[test]
    fn literal_kinds_follow_kotlin() {
        let tokens = tokenize(r"Season\s+(\d)|S(\d)|ab|(?:V|X)").unwrap();
        let letters: String = tokens
            .iter()
            .zip(literal_kinds(&tokens))
            .map(|(token, kind)| match (token, kind) {
                (Token::Literal(c), Some(LiteralKind::Run)) => c.to_ascii_uppercase(),
                (Token::Literal(_), Some(LiteralKind::Alternation)) => '*',
                (Token::Literal(c), _) => *c,
                _ => '_',
            })
            .collect();
        // "Seaso" is a run, the "n" before \s+ stands alone, the lone S before a group too, "ab" is a run, and the
        // single literals separated by | are a class.
        assert_eq!(letters, "SEASOn______S____AB__*_*_");
    }

    #[test]
    fn unsupported_syntax_is_rejected() {
        assert!(translate(r"\B", false).is_err());
        assert!(translate(r"(?i)a", false).is_err());
        assert!(translate(r"\p{Lu}", false).is_err());
        assert!(translate(r"[^\p{L}]", false).is_err());
        assert!(
            translate(r"s\d", true).is_err(),
            "a leading single literal whose two rules disagree"
        );
        assert!(
            translate(r"a\d", true).is_ok(),
            "a leading single literal whose rules agree"
        );
        assert!(translate(r"^.*s\d", true).is_err(), "after a greedy .*");
        assert!(translate(r"^.+s\d", true).is_err(), "after a greedy .+");
        assert!(
            translate(r"(?<=s\d{1,2})x", true).is_err(),
            "first in a lookbehind"
        );
        assert!(
            translate(r"(?<=ab|s\d{1,2})x", true).is_err(),
            "first in a later alternative of a lookbehind"
        );
        assert!(
            translate(r"(?<!ab|s\d{1,2})x", true).is_err(),
            "first in a later alternative of a negative lookbehind"
        );
        assert!(
            translate(r"(?:ab|s\d)x", true).is_ok(),
            "a later alternative of any other group tests the literal by its own rule"
        );
        assert!(
            translate(r"^.*?s\d", true).is_ok(),
            "a lazy .*? tests the literal by its own rule"
        );
        assert!(
            translate(r"x\s(?:Season|S)\d", true).is_ok(),
            "elsewhere a single literal is tested by its own rule"
        );
        assert!(
            translate("[\u{1F600}]", false).is_err(),
            "a class member outside the BMP"
        );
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
        let all = KotlinRegex::new(r"\d+", false).find_all("a1b22");
        assert_eq!(
            all.iter().map(KotlinMatch::as_str).collect::<Vec<_>>(),
            ["1", "22"]
        );
    }
}
