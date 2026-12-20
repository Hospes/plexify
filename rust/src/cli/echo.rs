//! What Clikt's `echo` does to a message before it prints it. Plexify's Clikt is the Mordant one, which renders every
//! message as preformatted text (Mordant 3.0.2's `Text` with `Whitespace.PRE`, `widgets/Text.kt`, and
//! `internal/Parsing.kt`), with no colors when the output isn't a terminal that takes them:
//!
//! - ANSI escape sequences are dropped (`internal/Constants.kt`'s `ANSI_RE`).
//! - A tab becomes spaces up to the next multiple of 8 cells.
//! - U+0085 (NEL) and U+2028 (LS) become line breaks.
//!
//! The run's own lines (the header, `Overrides:`, the totals) and Clikt's messages go through it; the pipeline's lines
//! don't (they use Kotlin's `println`).

use super::cell_width_table::CELL_WIDTH_TABLE;

const ESC: char = '\u{1b}';
const NEL: char = '\u{85}';
const LS: char = '\u{2028}';
const TAB_WIDTH: i32 = 8;

/// [message] as Mordant prints it, without its final line break.
pub fn render(message: &str) -> String {
    strip_ansi(message)
        .split('\n')
        .map(render_line)
        .collect::<Vec<_>>()
        .join("\n")
}

/// One line: tabs expanded by the cells before them, NEL and LS turned into line breaks.
fn render_line(line: &str) -> String {
    let mut rendered = String::new();
    let mut width: i32 = 0;
    for c in line.chars() {
        match c {
            NEL | LS => {
                rendered.push('\n');
                width = 0;
            }
            '\t' => {
                // Kotlin's `%` keeps the sign, so a line made narrower by a backspace gets more than 8 spaces.
                let spaces = TAB_WIDTH - width % TAB_WIDTH;
                rendered.push_str(&" ".repeat(spaces as usize));
                width += spaces;
            }
            _ => {
                rendered.push(c);
                width += cell_width(c);
            }
        }
    }
    rendered
}

/// [text] without the escape sequences `ANSI_RE` matches: `ESC ] … ESC \` (OSC), `ESC` and one of `@`–`Z` or `\`–`_`,
/// and `ESC [` parameters, intermediates and a final byte (CSI). An `ESC` that starts none of them stays.
fn strip_ansi(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut stripped = String::with_capacity(text.len());
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == ESC
            && let Some(length) = escape_length(&chars[index..])
        {
            index += length;
            continue;
        }
        stripped.push(chars[index]);
        index += 1;
    }
    stripped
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

/// The cells [c] takes in a terminal, as Mordant's `cellWidth` reads it from its table (`internal/cellwidth.kt`).
/// Mordant also counts a ZWJ emoji sequence as one 2-cell glyph; this port counts its code points one by one
/// (rust/MIGRATION.md, accepted differences).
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
