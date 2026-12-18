//! What a media file's path names, as the parser reads it (Kotlin: `domain/model/ParsedMediaInfo.kt`).

use std::fmt;

/// A guess from a file name. The provider's records are the truth; this is what they are searched by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedMediaInfo {
    Movie(Movie),
    Episode(Episode),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Movie {
    pub title: String,
    pub year: Option<String>,
    pub resolution: Option<String>,
    pub quality: Option<String>,
    pub hdr: Option<String>,
    pub release_group: Option<String>,
    pub edition: Option<String>,
    /// The movie ID the path names, which picks the match instead of a title search when it holds.
    pub media_id: Option<MediaId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Episode {
    pub show_title: String,
    pub season: Option<i32>,
    pub episode: i32,
    pub year: Option<String>,
    pub resolution: Option<String>,
    pub quality: Option<String>,
    pub hdr: Option<String>,
    pub release_group: Option<String>,
    pub edition: Option<String>,
    /// The last episode of a multi-episode file (`S01E01-E03` → 3); `None` for a single episode.
    pub last_episode: Option<i32>,
    /// The year closed the show name without brackets ("Doctor.Who.2005.S01E01"), so it may belong to the title
    /// instead ("Space.1999.S01E01" is *Space: 1999*).
    pub bare_show_year: bool,
    /// The number closing the show title read as the season ("Devil May Cry 2"), for a name with no season
    /// marker. Only the provider can tell it from a title's own number ("Kaiju No. 8"): a second reading.
    pub numbered_season: Option<NumberedSeason>,
    /// The show ID the path names.
    pub media_id: Option<MediaId>,
}

/// A show title without its closing number, and that number as a season.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NumberedSeason {
    pub show_title: String,
    pub season: i32,
}

/// A movie or show ID named in a path: an ID tag (`[tmdbid-8864]`, `{imdb-tt0361140}`), or the ID plexify names a
/// title by when it has nothing usable in a name (`tmdb-1721501 (2026)`). `from_title` marks an ID found where the
/// name's title is such an ID: the ID holds only when the record's title is one plexify would name so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaId {
    pub database: Database,
    pub id: String,
    pub from_title: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Database {
    Tmdb,
    Imdb,
}

impl Database {
    /// The enum constant's name, as Kotlin's `Database.name` gives it: "TMDB", "IMDB".
    pub fn name(self) -> &'static str {
        match self {
            Database::Tmdb => "TMDB",
            Database::Imdb => "IMDB",
        }
    }
}

impl fmt::Display for MediaId {
    /// As plexify names a title by it: "tmdb-8864", "imdb-tt0361140".
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.database.name().to_lowercase(), self.id)
    }
}

impl ParsedMediaInfo {
    pub fn resolution(&self) -> Option<&str> {
        match self {
            ParsedMediaInfo::Movie(movie) => movie.resolution.as_deref(),
            ParsedMediaInfo::Episode(episode) => episode.resolution.as_deref(),
        }
    }

    pub fn quality(&self) -> Option<&str> {
        match self {
            ParsedMediaInfo::Movie(movie) => movie.quality.as_deref(),
            ParsedMediaInfo::Episode(episode) => episode.quality.as_deref(),
        }
    }

    pub fn hdr(&self) -> Option<&str> {
        match self {
            ParsedMediaInfo::Movie(movie) => movie.hdr.as_deref(),
            ParsedMediaInfo::Episode(episode) => episode.hdr.as_deref(),
        }
    }

    pub fn release_group(&self) -> Option<&str> {
        match self {
            ParsedMediaInfo::Movie(movie) => movie.release_group.as_deref(),
            ParsedMediaInfo::Episode(episode) => episode.release_group.as_deref(),
        }
    }

    pub fn edition(&self) -> Option<&str> {
        match self {
            ParsedMediaInfo::Movie(movie) => movie.edition.as_deref(),
            ParsedMediaInfo::Episode(episode) => episode.edition.as_deref(),
        }
    }

    pub fn media_id(&self) -> Option<&MediaId> {
        match self {
            ParsedMediaInfo::Movie(movie) => movie.media_id.as_ref(),
            ParsedMediaInfo::Episode(episode) => episode.media_id.as_ref(),
        }
    }

    /// The movie's title or the show's.
    pub fn title(&self) -> &str {
        match self {
            ParsedMediaInfo::Movie(movie) => &movie.title,
            ParsedMediaInfo::Episode(episode) => &episode.show_title,
        }
    }

    /// Applies the user's CLI overrides on top of what was parsed. Season and episode offset only apply to
    /// episodes. A title or year override drops the ID the path names: the search runs as the user set it.
    pub fn with_overrides(
        self,
        title: Option<&str>,
        season: Option<i32>,
        year: Option<&str>,
        episode_offset: Option<i32>,
    ) -> ParsedMediaInfo {
        let keep_id = title.is_none() && year.is_none();
        match self {
            ParsedMediaInfo::Movie(movie) => ParsedMediaInfo::Movie(Movie {
                title: title.map_or(movie.title, str::to_string),
                year: year.map(str::to_string).or(movie.year),
                media_id: movie.media_id.filter(|_| keep_id),
                ..movie
            }),
            ParsedMediaInfo::Episode(episode) => {
                let offset = episode_offset.unwrap_or(0);
                ParsedMediaInfo::Episode(Episode {
                    show_title: title.map_or(episode.show_title, str::to_string),
                    season: season.or(episode.season),
                    episode: episode.episode.wrapping_add(offset),
                    last_episode: episode.last_episode.map(|last| last.wrapping_add(offset)),
                    year: year.map(str::to_string).or(episode.year),
                    media_id: episode.media_id.filter(|_| keep_id),
                    ..episode
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_id_prints_as_plexify_names_a_title() {
        let id = MediaId {
            database: Database::Imdb,
            id: "tt0361140".to_string(),
            from_title: false,
        };
        assert_eq!(id.to_string(), "imdb-tt0361140");
    }

    #[test]
    fn overrides_replace_parsed_values_and_drop_the_id() {
        let id = MediaId {
            database: Database::Tmdb,
            id: "42".to_string(),
            from_title: false,
        };
        let episode = ParsedMediaInfo::Episode(Episode {
            show_title: "show".to_string(),
            season: Some(1),
            episode: 3,
            last_episode: Some(4),
            media_id: Some(id.clone()),
            ..Episode::default()
        });

        let offset = episode
            .clone()
            .with_overrides(None, Some(2), None, Some(10));
        let ParsedMediaInfo::Episode(offset) = offset else {
            panic!("an episode stays an episode")
        };
        assert_eq!(
            (offset.season, offset.episode, offset.last_episode),
            (Some(2), 13, Some(14))
        );
        assert_eq!(
            offset.media_id,
            Some(id),
            "no title or year override keeps the ID"
        );

        let renamed = episode.with_overrides(Some("other"), None, None, None);
        assert_eq!(renamed.title(), "other");
        assert_eq!(renamed.media_id(), None);

        let movie = ParsedMediaInfo::Movie(Movie {
            title: "movie".to_string(),
            year: Some("2010".to_string()),
            ..Movie::default()
        });
        let ParsedMediaInfo::Movie(movie) =
            movie.with_overrides(None, Some(5), Some("2011"), Some(1))
        else {
            panic!()
        };
        assert_eq!(
            movie.year.as_deref(),
            Some("2011"),
            "season and offset don't apply to a movie"
        );
    }
}
