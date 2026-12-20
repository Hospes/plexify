//! What Clikt's `echo` does to a message before it prints it. Plexify's Clikt is the Mordant one, which renders every
//! message as preformatted text (Mordant 3.0.2's `Text` with `Whitespace.PRE`, `widgets/Text.kt`, and
//! `internal/Parsing.kt`), without colors (rust/MIGRATION.md, accepted differences):
//!
//! - ANSI escape sequences are dropped (`internal/Constants.kt`'s `ANSI_RE`).
//! - A tab becomes spaces up to the next multiple of 8 cells. Mordant measures the text before it word by word
//!   (`internal/cellwidth.kt`'s `stringCellWidth`), splitting at white space and at each escape sequence, so an emoji
//!   sequence counts as one glyph only within a word.
//! - U+0085 (NEL) and U+2028 (LS) become line breaks.
//!
//! The run's own lines (the header, `Overrides:`, the totals) and Clikt's messages go through it; the pipeline's lines
//! don't (they use Kotlin's `println`).

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use super::cell_width_table::CELL_WIDTH_TABLE;
use super::emoji_sequences::EMOJI_SEQUENCES;
use crate::kotlin::text;

const ESC: char = '\u{1b}';
const NEL: &str = "\u{85}";
const LS: &str = "\u{2028}";
const TAB_WIDTH: i32 = 8;

/// [message] as Mordant prints it, without its final line break.
pub fn render(message: &str) -> String {
    let words: Vec<String> = parse_ansi(message)
        .iter()
        .flat_map(|chunk| split_words(chunk))
        .collect();
    // Mordant's `splitLines`: a line feed ends a line, and one at the very end leaves an empty last line.
    let mut lines: Vec<Vec<&str>> = Vec::new();
    let mut line: Vec<&str> = Vec::new();
    for word in &words {
        if word == "\n" {
            lines.push(std::mem::take(&mut line));
        } else {
            line.push(word);
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    if words.last().is_some_and(|word| word == "\n") {
        lines.push(Vec::new());
    }
    lines
        .iter()
        .map(|line| render_line(line))
        .collect::<Vec<_>>()
        .join("\n")
}

/// One line's words: tabs expanded by the cells of the words before them, NEL and LS turned into line breaks.
fn render_line(words: &[&str]) -> String {
    let mut rendered = String::new();
    let mut width: i32 = 0;
    for &word in words {
        if word == NEL || word == LS {
            rendered.push('\n');
            width = 0;
        } else if word == "\t" {
            // Kotlin's `%` keeps the sign, so a line made narrower by a backspace gets more than 8 spaces.
            let spaces = TAB_WIDTH - width % TAB_WIDTH;
            rendered.push_str(&" ".repeat(spaces as usize));
            width += spaces;
        } else {
            rendered.push_str(word);
            width += string_cell_width(word);
        }
    }
    rendered
}

/// Mordant's `parseAnsi` without the styles: the text between the escape sequences, each piece apart. An `ESC` that
/// starts no sequence stays in the text.
fn parse_ansi(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut chunks = Vec::new();
    let mut chunk = String::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == ESC
            && let Some(length) = escape_length(&chars[index..])
        {
            if !chunk.is_empty() {
                chunks.push(std::mem::take(&mut chunk));
            }
            index += length;
            continue;
        }
        chunk.push(chars[index]);
        index += 1;
    }
    if !chunk.is_empty() {
        chunks.push(chunk);
    }
    chunks
}

/// Mordant's `splitWords`: runs of carriage returns, runs of other white space and runs of the rest, with each line
/// feed, tab, NEL and LS alone. White space is Kotlin's `isWhitespace`.
fn split_words(chunk: &str) -> Vec<String> {
    let kind = |c: char| match c {
        '\r' => 0,
        '\n' | '\t' | '\u{85}' | '\u{2028}' => 1,
        c if text::is_whitespace(c) => 2,
        _ => 3,
    };
    let mut words = Vec::new();
    let mut word = String::new();
    let mut current = -1;
    for c in chunk.chars() {
        let this = kind(c);
        if !word.is_empty() && (this == 1 || this != current) {
            words.push(std::mem::take(&mut word));
        }
        current = this;
        word.push(c);
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

/// The length of the escape sequence [chars] starts with (it starts with `ESC`), the regex's alternatives in order.
fn escape_length(chars: &[char]) -> Option<usize> {
    let second = *chars.get(1)?;
    if second == ']' {
        // `ESC\][^ESC]*ESC\\`: the next ESC must be followed by a backslash.
        if let Some(offset) = chars[2..].iter().position(|&c| c == ESC)
            && chars.get(2 + offset + 1) == Some(&'\\')
        {
            return Some(2 + offset + 2);
        }
    }
    if matches!(second, '@'..='Z' | '\\'..='_') {
        return Some(2);
    }
    if second == '[' {
        let mut end = 2;
        while chars.get(end).is_some_and(|c| ('0'..='?').contains(c)) {
            end += 1;
        }
        while chars.get(end).is_some_and(|c| (' '..='/').contains(c)) {
            end += 1;
        }
        if chars.get(end).is_some_and(|c| ('@'..='~').contains(c)) {
            return Some(end + 1);
        }
    }
    None
}

/// Mordant's `IntTrie` of emoji sequences: each node's children by code point, and the code points that end a sequence
/// there.
#[derive(Default)]
struct Trie {
    children: HashMap<u32, Trie>,
    values: HashSet<u32>,
}

static SEQUENCES: LazyLock<Trie> = LazyLock::new(|| {
    let mut root = Trie::default();
    for sequence in EMOJI_SEQUENCES {
        let (last, path) = sequence.split_last().expect("a sequence has code points");
        let mut node = &mut root;
        for code in path {
            node = node.children.entry(*code).or_default();
        }
        node.values.insert(*last);
    }
    root
});

/// Mordant's `couldStartEmojiSeq`.
fn could_start_emoji_sequence(code: u32) -> bool {
    (0x261d..=0x2764).contains(&code) || (0x1f344..=0x1faf8).contains(&code)
}

/// Mordant's `stringCellWidth`, step for step: an emoji sequence counts as 2 cells plus whatever follows its last
/// complete part, and one still open when [word] ends counts only what came after its first code point.
pub fn string_cell_width(word: &str) -> i32 {
    let mut sum = 0;
    let mut sum_since_zwj = 0;
    let mut sequence: Option<&Trie> = None;
    for c in word.chars() {
        let code = u32::from(c);
        let width = cell_width(c);
        if let Some(node) = sequence {
            sum_since_zwj += width;
            if node.values.contains(&code) {
                sum_since_zwj = 0;
            }
            sequence = node.children.get(&code);
            if sequence.is_none() {
                sum += sum_since_zwj + 2;
                sum_since_zwj = 0;
            } else {
                sum_since_zwj += width;
            }
        } else {
            if could_start_emoji_sequence(code) {
                sequence = SEQUENCES.children.get(&code);
            }
            if sequence.is_none() {
                sum += width;
            }
        }
    }
    sum + sum_since_zwj
}

/// The cells [c] takes in a terminal, as Mordant's `cellWidth` reads it from its table (`internal/cellwidth.kt`).
pub fn cell_width(c: char) -> i32 {
    let code = u32::from(c);
    if (0x20..=0x7e).contains(&code) {
        return 1;
    }
    if code == 0x08 || code == 0x7f {
        return -1;
    }
    let table = &CELL_WIDTH_TABLE;
    if code < table[0].0 || code > table[table.len() - 1].1 {
        return 1;
    }
    // Mordant's binary search, step for step: some ranges overlap, and the entry it lands on decides.
    let (mut min, mut max) = (0_i32, table.len() as i32 - 1);
    while max >= min {
        let mid = (min + max) / 2;
        let (low, high, width) = table[mid as usize];
        if code > high {
            min = mid + 1;
        } else if code < low {
            max = mid - 1;
        } else {
            return i32::from(width);
        }
    }
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_sequences_are_dropped_and_an_unfinished_one_stays() {
        assert_eq!(render("x\u{1b}[31my\u{1b}[0m"), "xy");
        assert_eq!(render("a\u{1b}]8;;http://x\u{1b}\\b"), "ab");
        // No terminator: `ESC ]` alone matches the two-character form.
        assert_eq!(render("a\u{1b}]8;;b"), "a8;;b");
        assert_eq!(render("a\u{1b}Mb\u{1b}"), "ab\u{1b}");
        assert_eq!(render("a\u{1b}[12"), "a\u{1b}[12");
    }

    #[test]
    fn tabs_fill_to_the_next_eighth_cell_and_line_breaks_restart_the_count() {
        assert_eq!(render("a\tb"), "a       b");
        assert_eq!(render("12345678\tb"), "12345678        b");
        assert_eq!(render("ab\ncd\te"), "ab\ncd      e");
        assert_eq!(render("ab\u{85}c\td\u{2028}e"), "ab\nc       d\ne");
        // A wide character takes two cells, a combining mark none, a backspace minus one.
        assert_eq!(render("日\tx"), "日      x");
        assert_eq!(render("e\u{301}\tx"), "e\u{301}       x");
        assert_eq!(render("\u{8}\tx"), "\u{8}         x");
    }

    #[test]
    fn line_breaks_and_empty_text_stay_as_they_are() {
        assert_eq!(render(""), "");
        assert_eq!(render("a\n"), "a\n");
        assert_eq!(render("\n\na"), "\n\na");
        assert_eq!(render("a\r\nb"), "a\r\nb");
    }

    #[test]
    fn the_table_gives_controls_and_marks_no_cells_and_wide_characters_two() {
        assert_eq!(cell_width('\u{0}'), 0);
        assert_eq!(cell_width('\u{9f}'), 0);
        assert_eq!(cell_width('\u{300}'), 0);
        assert_eq!(cell_width('é'), 1);
        assert_eq!(cell_width('Ж'), 1);
        assert_eq!(cell_width('日'), 2);
        assert_eq!(cell_width('\u{3000}'), 2);
        assert_eq!(cell_width('\u{10ffff}'), 1);
    }
}
