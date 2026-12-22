//! Printing a line as the Kotlin binary does: Kotlin/Native's `println` and Mordant's standard error both write
//! through the C runtime, whose streams are in text mode on Windows, so every `\n` there goes out as `\r\n`, the
//! ones inside the text included. On Linux the text goes out as it is.

use std::io::{self, Write};

/// Switches the Windows console to UTF-8 and leaves it so, as the Kotlin binary does. Text printed straight to the
/// console doesn't need this, but Plexify's piped output does: in an older code page, `plexify … | findstr mkv` (which
/// goes by the output page) and `plexify … | more` (which goes by the input one) show `✓` as `Γ£ô`.
pub fn use_utf8() {
    #[cfg(windows)]
    // SAFETY: plain calls. They fail when there is no console, which then needs no setting.
    unsafe {
        use windows_sys::Win32::System::Console::{SetConsoleCP, SetConsoleOutputCP};

        const UTF_8: u32 = 65001;
        SetConsoleCP(UTF_8);
        SetConsoleOutputCP(UTF_8);
    }
}

/// [line] and a line break on standard output (Kotlin: `println`).
pub fn println(line: &str) {
    write_line(&mut io::stdout().lock(), line);
}

/// [line] and a line break on standard error (Mordant: `fprintf(stderr, …)`).
pub fn eprintln(line: &str) {
    write_line(&mut io::stderr().lock(), line);
}

fn write_line(out: &mut dyn Write, line: &str) {
    // A closed pipe or a full disk has nowhere to be reported; Kotlin ignores a failed write too.
    let _ = out.write_all(with_line_break(line).as_bytes());
    let _ = out.flush();
}

/// [line] with its line break, in this platform's line endings.
pub fn with_line_break(line: &str) -> String {
    platform_line_endings(&format!("{line}\n"), cfg!(windows))
}

/// [text] with every `\n` written as `\r\n` when [windows], as the C runtime's text mode writes it.
pub fn platform_line_endings(text: &str, windows: bool) -> String {
    if windows {
        text.replace('\n', "\r\n")
    } else {
        text.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_writes_every_line_feed_as_a_carriage_return_and_line_feed() {
        assert_eq!(platform_line_endings("a\nb\r\n", true), "a\r\nb\r\r\n");
        assert_eq!(platform_line_endings("a\nb\r\n", false), "a\nb\r\n");
    }
}
