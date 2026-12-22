//! The Windows console after a run. Plexify's output is UTF-8, so once it is piped or saved to a file, a console left
//! in an older code page can show it garbled (`plexify … | findstr mkv`).

#![cfg(windows)]

use std::os::windows::process::CommandExt;
use std::process::Command;

/// A console of its own, without a window, so the test doesn't change the one it runs in.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[test]
fn a_run_switches_the_console_to_utf8() {
    // `findstr` goes by the output code page, `more` by the input one.
    let pages = "powershell -NoProfile -Command [Console]::InputEncoding.CodePage, [Console]::OutputEncoding.CodePage";
    let commands = format!(
        "\"chcp 437 >nul & {pages} & \"{}\" --version >nul & {pages}\"",
        env!("CARGO_BIN_EXE_plexify")
    );
    let output = Command::new("cmd")
        .args(["/d", "/s", "/c"])
        .raw_arg(commands)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .expect("cmd runs");

    let pages = String::from_utf8_lossy(&output.stdout);
    let pages: Vec<&str> = pages.split_whitespace().collect();
    assert_eq!(pages, ["437", "437", "65001", "65001"]);
}
