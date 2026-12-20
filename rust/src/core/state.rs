//! The keys the run keeps what it found and decided under (Kotlin: `ShowState.kt`, and the keys of
//! `MetadataCache.kt`).

use std::collections::HashMap;

use crate::domain::matching::ranker::TitleSeason;
use crate::domain::model::{CanonicalShow, MediaId, MediaSearchResult};

/// The key a show's matches and what the run decided about it are kept under: the title and year it was searched by,
/// or, for a show found by the ID in its path, that ID with the title and year it was ranked for (two shows may share a
/// cleaned title).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ShowKey {
    Searched {
        title: String,
        year: Option<String>,
    },
    /// The ID as plexify names a title by it ("tmdb-1721501"): one key whichever part of the path the ID was read
    /// from. Made from a [`MediaId`] only ([`ShowKey::by_id`]), so no other spelling of the ID makes another key.
    ById {
        id: String,
        title: String,
        year: Option<String>,
    },
}

impl ShowKey {
    pub fn searched(title: &str, year: Option<&str>) -> ShowKey {
        ShowKey::Searched {
            title: title.to_string(),
            year: year.map(str::to_string),
        }
    }

    pub fn by_id(id: &MediaId, title: &str, year: Option<&str>) -> ShowKey {
        ShowKey::ById {
            id: id.to_string(),
            title: title.to_string(),
            year: year.map(str::to_string),
        }
    }
}

/// A release season of the show [show](SeasonKey::show) names: the season its files are filed in, as named or
/// defaulted.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SeasonKey {
    pub show: ShowKey,
    pub season: i32,
}

/// What the run decided about one [`ShowKey`], so later files of the show don't decide or report it again.
#[derive(Debug, Default)]
pub struct ShowState {
    /// The season the title names (an anime arc), once the title is matched; `None` when it names none.
    pub title_season: Option<TitleSeason>,
    /// The title ends in an arc no season title of the matched show places.
    pub names_unplaced_arc: bool,
    /// Whether the number closing the title is the season; `None` until decided.
    pub number_is_season: Option<bool>,
    /// [title_season](ShowState::title_season) has been reported.
    pub title_season_reported: bool,
    /// The show each release season was placed in, so later files of the season go to the same show.
    pub season_shows: HashMap<i32, CanonicalShow>,
}

/// The [`ShowState`] of every show key of the run.
#[derive(Debug, Default)]
pub struct ShowStates {
    states: HashMap<ShowKey, ShowState>,
}

impl ShowStates {
    pub fn get(&mut self, key: &ShowKey) -> &mut ShowState {
        self.states.entry(key.clone()).or_default()
    }

    /// The show the release season [key] was placed in, if it was yet.
    pub fn season_show(&mut self, key: &SeasonKey) -> Option<CanonicalShow> {
        self.get(&key.show).season_shows.get(&key.season).cloned()
    }

    /// Places the release season [key] in [show], for the rest of its files.
    pub fn place_season(&mut self, key: &SeasonKey, show: CanonicalShow) {
        self.get(&key.show).season_shows.insert(key.season, show);
    }
}

/// The provider show a season or episode groups belong to: its TMDB ID, else its IMDb ID, else its title.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ShowIdentity {
    Tmdb(String),
    Imdb(String),
    Title(String),
}

/// The provider show this is, as its seasons and episode groups are cached.
pub fn identity(show: &CanonicalShow) -> ShowIdentity {
    if let Some(id) = &show.tmdb_id {
        ShowIdentity::Tmdb(id.clone())
    } else if let Some(id) = &show.imdb_id {
        ShowIdentity::Imdb(id.clone())
    } else {
        ShowIdentity::Title(show.title.clone())
    }
}

/// A TMDB record, as its aliases and external IDs are cached: movies and shows are numbered apart.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TmdbRecord {
    pub is_show: bool,
    pub id: String,
}

/// The TMDB record a search result is; `None` when it has no TMDB ID.
pub fn record(result: &MediaSearchResult) -> Option<TmdbRecord> {
    result.common().tmdb_id.as_ref().map(|id| TmdbRecord {
        is_show: result.is_show(),
        id: id.clone(),
    })
}
