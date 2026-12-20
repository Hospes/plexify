//! Kotlin/Native's rules for text, regular expressions and printed lines, where Rust's differ. The port uses these wherever the
//! Kotlin code relies on them, so both versions read names the same way (rust/MIGRATION.md, "Known traps").

pub mod args;
pub mod console;
pub mod double;
pub mod pattern;
pub mod text;
pub mod unicode;
