//! Plexify organizes movie and TV show files into a clean library for Plex and Jellyfin. [`cli`] reads the command line
//! and [`app`] runs it; [`core`] is the pipeline: parse, search, consolidate, format, organize.

pub mod app;
pub mod cli;
pub mod core;
pub mod data;
pub mod domain;
pub mod files;
pub mod logging;
pub mod platform;
