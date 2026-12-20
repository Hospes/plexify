//! The pipeline (Kotlin: `core/`): a file's path parsed, its movie or show and episode looked up and matched, and the
//! file organized, each file reported once ([`processor`]).
//!
//! What a step prints, it prints as it goes, at the depth Kotlin prints it, so the verbose output reads the same.

pub mod episode_resolver;
pub mod match_search;
pub mod movie_matcher;
pub mod processor;
pub mod repository;
pub mod show_matcher;
pub mod state;

use crate::domain::model::{CanonicalEpisode, CanonicalMedia, CanonicalMovie, CanonicalShow};
use crate::kotlin::text;

/// A short label for a movie in the concise output: "Inception (2010)" (Kotlin: `describe()`).
pub fn describe_movie(movie: &CanonicalMovie) -> String {
    format!("{}{}", movie.title, in_parens(movie.year))
}

/// A show with its ID tags: "Ghosts (2019) [tmdbid-1] {imdb-tt1}".
pub fn describe_show(show: &CanonicalShow) -> String {
    let mut described = format!("{}{}", show.title, in_parens(show.year));
    if let Some(tmdb_id) = &show.tmdb_id {
        described.push_str(&format!(" [tmdbid-{tmdb_id}]"));
    }
    if let Some(imdb_id) = &show.imdb_id {
        described.push_str(&format!(" {{imdb-{imdb_id}}}"));
    }
    described
}

/// "S01E02 - Title", or "S01E02-E03 - Title" for a multi-episode file.
pub fn describe_episode(episode: &CanonicalEpisode) -> String {
    let last = episode
        .last_episode
        .map_or(String::new(), |last| format!("-E{}", pad2(last)));
    format!(
        "S{}E{}{last} - {}",
        pad2(episode.season),
        pad2(episode.episode),
        episode.title
    )
}

pub fn describe(media: &CanonicalMedia) -> String {
    match media {
        CanonicalMedia::Movie(movie) => describe_movie(movie),
        CanonicalMedia::TvShow(show) => describe_show(show),
    }
}

fn in_parens(year: Option<i32>) -> String {
    year.map_or(String::new(), |year| format!(" ({year})"))
}

/// The number padded to two digits, as Kotlin's `toString().padStart(2, '0')` pads it ("-1" stays "-1").
pub fn pad2(number: i32) -> String {
    text::pad_start(&number.to_string(), 2, '0')
}
