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
    /// The episode the name would be if the number leading it ("[02] The Bourne Supremacy (2004)") were an episode's,
    /// not the movie's place in a collection. Such a name needs a surer match.
    pub as_episode: Option<Box<Episode>>,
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
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MediaId {
    pub database: Database,
    pub id: String,
    pub from_title: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
    ///
    /// A name that may be a numbered movie's is read as the episode's once the user gives a season or an episode
    /// offset, which only a show has, or a title: such a movie's name has its own, a numbered episode's may not.
    pub fn with_overrides(
        self,
        title: Option<&str>,
        season: Option<i32>,
        year: Option<&str>,
        episode_offset: Option<i32>,
    ) -> ParsedMediaInfo {
        let keep_id = title.is_none() && year.is_none();
        let names_show = title.is_some() || season.is_some() || episode_offset.is_some();
        match self {
            ParsedMediaInfo::Movie(Movie {
                as_episode: Some(episode),
                ..
            }) if names_show => ParsedMediaInfo::Episode(*episode).with_overrides(
                title,
                season,
                year,
                episode_offset,
            ),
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

/// The "golden record" of a movie or show after verification (Kotlin: `CanonicalMedia`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CanonicalMedia {
    Movie(CanonicalMovie),
    TvShow(CanonicalShow),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CanonicalMovie {
    pub title: String,
    /// `None` when the provider has no date yet (announced titles).
    pub year: Option<i32>,
    pub imdb_id: Option<String>,
    pub tmdb_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CanonicalShow {
    pub title: String,
    /// `None` when the provider has no date yet (announced titles).
    pub year: Option<i32>,
    pub imdb_id: Option<String>,
    pub tmdb_id: Option<String>,
}

impl fmt::Display for CanonicalMovie {
    /// As Kotlin's data class prints it: `Movie(title=Inception, year=2010, imdbId=null, tmdbId=27205)`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Movie(title={}, year={}, imdbId={}, tmdbId={})",
            self.title,
            or_null(self.year),
            or_null(self.imdb_id.as_ref()),
            or_null(self.tmdb_id.as_ref())
        )
    }
}

impl fmt::Display for CanonicalShow {
    /// As Kotlin's data class prints it: `TvShow(title=.hack, year=2002, imdbId=null, tmdbId=8864)`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "TvShow(title={}, year={}, imdbId={}, tmdbId={})",
            self.title,
            or_null(self.year),
            or_null(self.imdb_id.as_ref()),
            or_null(self.tmdb_id.as_ref())
        )
    }
}

/// A value as Kotlin's string templates print it: "null" when there is none.
pub fn or_null(value: Option<impl fmt::Display>) -> String {
    value.map_or_else(|| "null".to_string(), |value| value.to_string())
}

/// One episode of a show; for a multi-episode file, its first episode, with [last_episode] set.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CanonicalEpisode {
    pub show: CanonicalShow,
    pub season: i32,
    pub episode: i32,
    /// The episode's own title; the joined titles for a multi-episode file.
    pub title: String,
    /// The last episode of a multi-episode file, in the same season; `None` for a single episode.
    pub last_episode: Option<i32>,
}

/// A season of a show and its episodes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalSeason {
    pub show: CanonicalShow,
    pub season_number: i32,
    pub episodes: Vec<CanonicalEpisode>,
}

/// An alternative ordering of a show's episodes (a TMDB "episode group"), e.g. an anime TMDB keeps as one 24-episode
/// season but releases split into two 12-episode cours. Each part lists the show's real episodes in the order the
/// alternative numbering uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpisodeGroup {
    pub name: String,
    pub kind: EpisodeGroupType,
    pub parts: Vec<EpisodeGroupPart>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpisodeGroupPart {
    pub name: String,
    pub order: i32,
    pub episodes: Vec<CanonicalEpisode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EpisodeGroupType {
    OriginalAirDate,
    Absolute,
    Dvd,
    Digital,
    StoryArc,
    Production,
    Tv,
}

impl EpisodeGroupType {
    pub const ALL: [EpisodeGroupType; 7] = [
        EpisodeGroupType::OriginalAirDate,
        EpisodeGroupType::Absolute,
        EpisodeGroupType::Dvd,
        EpisodeGroupType::Digital,
        EpisodeGroupType::StoryArc,
        EpisodeGroupType::Production,
        EpisodeGroupType::Tv,
    ];

    /// The Kotlin enum constant's name ("ORIGINAL_AIR_DATE", "TV", …).
    pub fn name(self) -> &'static str {
        match self {
            EpisodeGroupType::OriginalAirDate => "ORIGINAL_AIR_DATE",
            EpisodeGroupType::Absolute => "ABSOLUTE",
            EpisodeGroupType::Dvd => "DVD",
            EpisodeGroupType::Digital => "DIGITAL",
            EpisodeGroupType::StoryArc => "STORY_ARC",
            EpisodeGroupType::Production => "PRODUCTION",
            EpisodeGroupType::Tv => "TV",
        }
    }
}

/// A provider's search result (Kotlin: `MediaSearchResult`).
#[derive(Debug, Clone, PartialEq)]
pub enum MediaSearchResult {
    Movie(SearchResult),
    TvShow(SearchResult, SeasonTitles),
}

/// What a movie and a show result share.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SearchResult {
    pub title: String,
    pub year: Option<String>,
    pub imdb_id: Option<String>,
    pub tmdb_id: Option<String>,
    pub provider: String,
    pub match_confidence: f64,
    /// The title in the media's original language, when the provider supplies one.
    pub original_title: Option<String>,
    /// Known aliases (translations, romanizations, working titles) usable for matching.
    pub alternative_titles: Vec<String>,
}

/// Alternative titles naming one season of a show (an anime arc's own title), by season number: a map that keeps the
/// order titles were added in, as Kotlin's `LinkedHashMap` does, and compares as a map.
#[derive(Debug, Clone, Default)]
pub struct SeasonTitles(Vec<(String, i32)>);

impl SeasonTitles {
    /// The titles in order; a title given twice keeps its first place and its last season, as `associate` does.
    pub fn from_pairs(pairs: impl IntoIterator<Item = (String, i32)>) -> SeasonTitles {
        let mut titles = SeasonTitles::default();
        for (title, season) in pairs {
            titles.insert(title, season);
        }
        titles
    }

    pub fn insert(&mut self, title: String, season: i32) {
        match self.0.iter_mut().find(|(existing, _)| *existing == title) {
            Some(entry) => entry.1 = season,
            None => self.0.push((title, season)),
        }
    }

    pub fn get(&self, title: &str) -> Option<i32> {
        self.0
            .iter()
            .find(|(existing, _)| existing == title)
            .map(|&(_, season)| season)
    }

    pub fn contains(&self, title: &str) -> bool {
        self.get(title).is_some()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, i32)> {
        self.0
            .iter()
            .map(|(title, season)| (title.as_str(), *season))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl PartialEq for SeasonTitles {
    fn eq(&self, other: &SeasonTitles) -> bool {
        self.0.len() == other.0.len()
            && self
                .iter()
                .all(|(title, season)| other.get(title) == Some(season))
    }
}

impl MediaSearchResult {
    pub fn common(&self) -> &SearchResult {
        match self {
            MediaSearchResult::Movie(result) | MediaSearchResult::TvShow(result, _) => result,
        }
    }

    pub fn is_show(&self) -> bool {
        matches!(self, MediaSearchResult::TvShow(..))
    }

    /// The titles naming one season, for a show; none for a movie.
    pub fn season_titles(&self) -> Option<&SeasonTitles> {
        match self {
            MediaSearchResult::Movie(_) => None,
            MediaSearchResult::TvShow(_, titles) => Some(titles),
        }
    }

    /// Every title this result is known by, for similarity scoring: its title, original title and aliases, each once.
    pub fn all_titles(&self) -> Vec<String> {
        let result = self.common();
        let mut titles: Vec<String> = Vec::new();
        let candidates = std::iter::once(&result.title)
            .chain(&result.original_title)
            .chain(&result.alternative_titles);
        for title in candidates {
            if !titles.contains(title) {
                titles.push(title.clone());
            }
        }
        titles
    }
}

/// The aliases a provider lists for one of its records (translations, romanizations, working titles).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AlternativeTitles {
    pub titles: Vec<String>,
    /// Titles naming one season of a show (an anime arc's own title), by season number.
    pub season_titles: SeasonTitles,
}

/// IDs other databases use for a matched movie or show.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExternalIds {
    pub imdb_id: Option<String>,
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

    #[test]
    fn a_name_that_may_be_a_numbered_movies_is_an_episodes_once_the_options_are_for_a_show() {
        let id = MediaId {
            database: Database::Tmdb,
            id: "64196".to_string(),
            from_title: false,
        };
        let numbered = ParsedMediaInfo::Movie(Movie {
            title: "overlord".to_string(),
            as_episode: Some(Box::new(Episode {
                episode: 12,
                media_id: Some(id.clone()),
                ..Episode::default()
            })),
            ..Movie::default()
        });
        let read = |title, season, year, offset| {
            let parsed = numbered.clone().with_overrides(title, season, year, offset);
            match parsed {
                ParsedMediaInfo::Episode(episode) => Some((
                    episode.show_title,
                    episode.season,
                    episode.episode,
                    episode.media_id,
                )),
                ParsedMediaInfo::Movie(_) => None,
            }
        };
        assert_eq!(
            read(Some("Overlord"), None, None, None),
            Some(("Overlord".to_string(), None, 12, None))
        );
        assert_eq!(
            read(None, Some(1), None, None),
            Some((String::new(), Some(1), 12, Some(id.clone())))
        );
        assert_eq!(
            read(None, None, None, Some(-10)),
            Some((String::new(), None, 2, Some(id)))
        );
        assert_eq!(read(None, None, Some("2015"), None), None);
        assert_eq!(read(None, None, None, None), None);
    }
}
