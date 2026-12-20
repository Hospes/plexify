//! Files: where they are, how a folder is walked, and how a file gets into the library (Kotlin: the file code of
//! `core/`).

pub mod fs;
mod glibc_errors;
mod libgen;
pub mod name_order;
pub mod organizer;
pub mod path;
pub mod walk;
