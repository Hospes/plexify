//! Argument files: a command-line token `@name` stands for the tokens in the file `name` (Clikt 5.1.0, on by default).
//! Mordant 3.0.2 reads the file (`readFileIfExists`, native) and Clikt splits it like a shell (`parsers/atfile.kt`).

use std::fs::File;
use std::io::{BufReader, Read};

use crate::kotlin::text;

/// Why an argument file gave no tokens, as Clikt words it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgFileError {
    /// `"$filename not found"`: the file couldn't be opened.
    NotFound(String),
    /// `"incorrect format in file $filename line $lineNumber: $message"`, the line counted from 0.
    InvalidFormat {
        file: String,
        line: usize,
        message: &'static str,
    },
}

impl ArgFileError {
    pub fn message(&self) -> String {
        match self {
            ArgFileError::NotFound(file) => format!("{file} not found"),
            ArgFileError::InvalidFormat {
                file,
                line,
                message,
            } => format!("incorrect format in file {file} line {line}: {message}"),
        }
    }
}

/// The tokens of the argument file [name].
pub fn tokens(name: &str) -> Result<Vec<String>, ArgFileError> {
    let text = read(name).ok_or_else(|| ArgFileError::NotFound(name.to_string()))?;
    shlex(name, &text)
}

/// The file's text as Mordant reads it: `fopen(name, "r")`, then `fgets` into a 64 KiB buffer until a read gives
/// nothing, each piece decoded as UTF-8 up to its first NUL. On Windows the C runtime's text mode turns `\r\n` into
/// `\n` and ends the file at the first Ctrl-Z. `None` when the file can't be opened; a read that fails (a folder on
/// Linux) ends the text.
fn read(name: &str) -> Option<String> {
    let file = File::open(name).ok()?;
    let mut bytes = Vec::new();
    // Like fgets, stop at the first failed read and keep what came before.
    let _ = BufReader::new(file).read_to_end(&mut bytes);
    if cfg!(windows) {
        bytes = text_mode(&bytes);
    }
    let mut text = String::new();
    let mut reader = &bytes[..];
    loop {
        let piece = next_fgets_piece(&mut reader);
        let piece = match piece.iter().position(|&byte| byte == 0) {
            Some(nul) => &piece[..nul],
            None => piece,
        };
        if piece.is_empty() {
            break;
        }
        text.push_str(&String::from_utf8_lossy(piece));
    }
    Some(text)
}

/// What one `fgets(buffer, 64 * 1024, file)` reads: up to and including a line feed, at most 65,535 bytes.
fn next_fgets_piece<'a>(reader: &mut &'a [u8]) -> &'a [u8] {
    const MAX: usize = 64 * 1024 - 1;
    let limit = reader.len().min(MAX);
    let end = reader[..limit]
        .iter()
        .position(|&byte| byte == b'\n')
        .map_or(limit, |newline| newline + 1);
    let (piece, rest) = reader.split_at(end);
    *reader = rest;
    piece
}

/// The bytes the Windows C runtime's text mode reads: `\r\n` as `\n`, and nothing from the first Ctrl-Z on.
fn text_mode(bytes: &[u8]) -> Vec<u8> {
    let end = bytes
        .iter()
        .position(|&byte| byte == 0x1a)
        .unwrap_or(bytes.len());
    let mut read = Vec::with_capacity(end);
    let mut index = 0;
    while index < end {
        if bytes[index] == b'\r' && index + 1 < end && bytes[index + 1] == b'\n' {
            index += 1;
            continue;
        }
        read.push(bytes[index]);
        index += 1;
    }
    read
}

/// Clikt's `shlex`: tokens split at white space, with `'` and `"` quotes, `\` escapes and line continuations, and `#`
/// comments.
pub fn shlex(file: &str, text: &str) -> Result<Vec<String>, ArgFileError> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut quote: Option<char> = None;
    let mut in_token = false;
    let mut token = String::new();
    let mut index = 0;
    let error = |index: usize, message: &'static str| ArgFileError::InvalidFormat {
        file: file.to_string(),
        line: chars[..index].iter().filter(|&&c| c == '\n').count(),
        message,
    };
    while index < chars.len() {
        let c = chars[index];
        if matches!(c, '\r' | '\n') && quote.is_some() {
            token.push(c);
            index += 1;
        } else if c == '\\' {
            if index + 1 >= chars.len() {
                return Err(error(index, "file ends with \\"));
            }
            if matches!(chars[index + 1], '\r' | '\n') {
                index += 1;
                while index < chars.len() && text::is_whitespace(chars[index]) {
                    index += 1;
                }
            } else {
                in_token = true;
                token.push(chars[index + 1]);
                index += 2;
            }
        } else if Some(c) == quote {
            quote = None;
            index += 1;
        } else if c == '#' && quote.is_none() {
            match chars[index..].iter().position(|&c| c == '\n') {
                Some(offset) => index += offset,
                None => break,
            }
        } else if matches!(c, '"' | '\'') && quote.is_none() {
            in_token = true;
            quote = Some(c);
            index += 1;
        } else if text::is_whitespace(c) && quote.is_none() {
            if in_token {
                tokens.push(std::mem::take(&mut token));
                in_token = false;
            }
            index += 1;
        } else {
            in_token = true;
            token.push(c);
            index += 1;
        }
    }
    if quote.is_some() {
        return Err(error(index, "unclosed quote"));
    }
    if in_token {
        tokens.push(token);
    }
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(text: &str) -> Result<Vec<String>, String> {
        shlex("f", text).map_err(|error| error.message())
    }

    #[test]
    fn tokens_are_split_like_a_shell_splits_them() {
        assert_eq!(
            split("a 'b c' \"d\"e '' x\\ y #c\n z#w\nq").unwrap(),
            ["a", "b c", "de", "", "x y", "z", "q"]
        );
        assert_eq!(split("a\\\n   b").unwrap(), ["ab"]);
        assert_eq!(split("'a\nb' 'it\\'s'").unwrap(), ["a\nb", "it's"]);
        assert_eq!(split("a\u{3000}b\u{85}c").unwrap(), ["a", "b\u{85}c"]);
    }

    #[test]
    fn a_bad_file_names_the_line_counted_from_zero() {
        assert_eq!(
            split("a\n\"unclosed\n"),
            Err("incorrect format in file f line 2: unclosed quote".to_string())
        );
        assert_eq!(
            split("abc\\"),
            Err("incorrect format in file f line 0: file ends with \\".to_string())
        );
    }

    #[test]
    fn fgets_reads_a_line_at_a_time_up_to_the_buffer() {
        let bytes = [b"ab\ncd".as_slice(), &[b'x'; 70_000]].concat();
        let mut reader = &bytes[..];
        assert_eq!(next_fgets_piece(&mut reader), b"ab\n");
        assert_eq!(next_fgets_piece(&mut reader).len(), 65_535);
        assert_eq!(next_fgets_piece(&mut reader).len(), 70_002 - 65_535);
        assert!(next_fgets_piece(&mut reader).is_empty());
    }

    #[test]
    fn text_mode_drops_the_carriage_return_of_a_line_break_and_stops_at_ctrl_z() {
        assert_eq!(text_mode(b"a\r\nb\rc\r\r\nd\x1ae"), b"a\nb\rc\r\nd");
    }
}
