//! Rules of the Kotlin/Native runtime the program still follows: how the command line is split, how lines are printed,
//! and how doubles compare (rust/MIGRATION.md, Phase 8).

pub mod args;
pub mod console;
pub mod double;
