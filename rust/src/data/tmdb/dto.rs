//! TMDB's responses (Kotlin: `data/tmdb/dto/`), read by the rules of [`crate::data::json`], and what Plexify makes of
//! them (Kotlin: `TmdbMappers.kt`). Each reader reads the fields a Kotlin DTO declares, by their serial names, and
//! fails on a missing required one as kotlinx does, naming the DTO's serial name.

use std::sync::LazyLock;

use serde_json::Value;

use crate::data::AliasLookup;
use crate::data::json::{
    JsonResult, Path, int, int_or, list, missing, object, optional_string, require_fields, string,
};
use crate::domain::matching::similarity::calculate_title_confidence;
use crate::domain::model::{
    AlternativeTitles, CanonicalEpisode, CanonicalSeason, CanonicalShow, EpisodeGroup,
    EpisodeGroupPart, EpisodeGroupType, ExternalIds, MediaSearchResult, SearchResult, SeasonTitles,
};
use crate::kotlin::double;
use crate::kotlin::pattern::KotlinRegex;
use crate::kotlin::text;

const DTO_PACKAGE: &str = "io.github.hospes.plexify.data.tmdb.dto";
const PROVIDER: &str = "TMDb";

fn serial_name(class: &str) -> String {
    format!("{DTO_PACKAGE}.{class}")
}

// --- Search results ---

/// A movie of a search or a find (Kotlin: `TmdbMediaItemDto.Movie`, serial name "movie").
#[derive(Debug, Clone, PartialEq)]
pub struct MovieItem {
    pub id: String,
    pub title: String,
    pub original_title: String,
    pub release_date: Option<String>,
}

/// A show of a search or a find (Kotlin: `TmdbMediaItemDto.TvShow`, serial name "tv").
#[derive(Debug, Clone, PartialEq)]
pub struct TvItem {
    pub id: String,
    pub title: String,
    pub original_title: String,
    pub first_air_date: Option<String>,
}

/// An item of `search/multi`, told apart by its `media_type`; a person, or anything else, is `Unknown`.
#[derive(Debug, Clone, PartialEq)]
pub enum MediaItem {
    Movie(MovieItem),
    TvShow(TvItem),
    Unknown,
}

pub fn movie_item(value: &Value, path: &Path) -> JsonResult<MovieItem> {
    let (mut id, mut title, mut original_title, mut release_date) = (None, None, None, None);
    for (key, value) in object(value, path)? {
        let at = path.key(key);
        match key.as_str() {
            "id" => id = Some(string(value, &at)?),
            "title" => title = Some(string(value, &at)?),
            "original_title" => original_title = Some(string(value, &at)?),
            "release_date" => release_date = optional_string(value, &at)?,
            _ => {}
        }
    }
    let absent = missing(&[
        ("id", id.is_some()),
        ("title", title.is_some()),
        ("original_title", original_title.is_some()),
    ]);
    require_fields(&absent, "movie", path)?;
    Ok(MovieItem {
        id: id.unwrap_or_default(),
        title: title.unwrap_or_default(),
        original_title: original_title.unwrap_or_default(),
        release_date,
    })
}

pub fn tv_item(value: &Value, path: &Path) -> JsonResult<TvItem> {
    let (mut id, mut title, mut original_title, mut first_air_date) = (None, None, None, None);
    for (key, value) in object(value, path)? {
        let at = path.key(key);
        match key.as_str() {
            "id" => id = Some(string(value, &at)?),
            "name" => title = Some(string(value, &at)?),
            "original_name" => original_title = Some(string(value, &at)?),
            "first_air_date" => first_air_date = optional_string(value, &at)?,
            _ => {}
        }
    }
    let absent = missing(&[
        ("id", id.is_some()),
        ("name", title.is_some()),
        ("original_name", original_title.is_some()),
    ]);
    require_fields(&absent, "tv", path)?;
    Ok(TvItem {
        id: id.unwrap_or_default(),
        title: title.unwrap_or_default(),
        original_title: original_title.unwrap_or_default(),
        first_air_date,
    })
}

/// A polymorphic item: its `media_type` picks the type, and one kotlinx has no type for reads as `Unknown`, as the
/// `nonstrict` configuration's default deserializer does.
pub fn media_item(value: &Value, path: &Path) -> JsonResult<MediaItem> {
    let fields = object(value, path)?;
    let media_type = match fields.get("media_type") {
        None | Some(Value::Null) => None,
        Some(kind) => Some(string(kind, &path.key("media_type"))?),
    };
    match media_type.as_deref() {
        Some("movie") => movie_item(value, path).map(MediaItem::Movie),
        Some("tv") => tv_item(value, path).map(MediaItem::TvShow),
        _ => Ok(MediaItem::Unknown),
    }
}

/// `search/multi` (Kotlin: `TmdbSearchResponseDto`).
pub fn search_response(value: &Value, path: &Path) -> JsonResult<Vec<MediaItem>> {
    let mut items = Vec::new();
    for (key, value) in object(value, path)? {
        if key == "results" {
            items = list(value, &path.key(key), media_item)?;
        }
    }
    Ok(items)
}

/// `search/movie`, whose results carry no `media_type` (Kotlin: `TmdbMovieSearchResponseDto`).
pub fn movie_search_response(value: &Value, path: &Path) -> JsonResult<Vec<MovieItem>> {
    let mut items = Vec::new();
    for (key, value) in object(value, path)? {
        if key == "results" {
            items = list(value, &path.key(key), movie_item)?;
        }
    }
    Ok(items)
}

/// `find/{external_id}`: the movies and shows another database's ID names (Kotlin: `TmdbFindResponseDto`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FindResponse {
    pub movies: Vec<MovieItem>,
    pub shows: Vec<TvItem>,
}

pub fn find_response(value: &Value, path: &Path) -> JsonResult<FindResponse> {
    let mut found = FindResponse::default();
    for (key, value) in object(value, path)? {
        let at = path.key(key);
        match key.as_str() {
            "movie_results" => found.movies = list(value, &at, movie_item)?,
            "tv_results" => found.shows = list(value, &at, tv_item)?,
            _ => {}
        }
    }
    Ok(found)
}

// --- Alternative titles ---

#[derive(Debug, Clone, PartialEq)]
pub struct AlternativeTitle {
    pub title: String,
    pub kind: Option<String>,
}

fn alternative_title(value: &Value, path: &Path) -> JsonResult<AlternativeTitle> {
    let (mut title, mut kind) = (None, None);
    for (key, value) in object(value, path)? {
        let at = path.key(key);
        match key.as_str() {
            "iso_3166_1" => {
                optional_string(value, &at)?;
            }
            "title" => title = Some(string(value, &at)?),
            "type" => kind = optional_string(value, &at)?,
            _ => {}
        }
    }
    require_fields(
        &missing(&[("title", title.is_some())]),
        &serial_name("TmdbAlternativeTitleDto"),
        path,
    )?;
    Ok(AlternativeTitle {
        title: title.unwrap_or_default(),
        kind,
    })
}

/// `movie/{id}/alternative_titles` lists them under "titles", `tv/{id}/alternative_titles` under "results" (Kotlin:
/// `TmdbAlternativeTitlesDto`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AlternativeTitlesDto {
    pub titles: Vec<AlternativeTitle>,
    pub results: Vec<AlternativeTitle>,
}

pub fn alternative_titles(value: &Value, path: &Path) -> JsonResult<AlternativeTitlesDto> {
    let mut dto = AlternativeTitlesDto::default();
    for (key, value) in object(value, path)? {
        let at = path.key(key);
        match key.as_str() {
            "titles" => dto.titles = list(value, &at, alternative_title)?,
            "results" => dto.results = list(value, &at, alternative_title)?,
            _ => {}
        }
    }
    Ok(dto)
}

/// "Season 5", "Season 5 Romaji", "S3"; not "Specials" or "Shortened title".
static SEASON_TYPE: LazyLock<KotlinRegex> =
    LazyLock::new(|| KotlinRegex::new(r"\b(?:season|s)\s*0*(\d{1,3})\b", true));

fn season_of_type(kind: &str) -> Option<i32> {
    SEASON_TYPE
        .find(kind)
        .and_then(|found| found.group(1).parse().ok())
}

impl AlternativeTitlesDto {
    pub fn all(&self) -> impl Iterator<Item = &AlternativeTitle> {
        self.titles.iter().chain(&self.results)
    }

    /// Titles that name one season of a show, by season number. TMDB tags an anime arc's own title with its season
    /// in the type ("Kimetsu no Yaiba: Hashira Geiko-hen" is "Season 5 Romaji"). A title also listed untagged, or
    /// under several seasons, names the whole show and is left out.
    pub fn season_titles(&self) -> SeasonTitles {
        let mut grouped: Vec<(&str, Vec<Option<i32>>)> = Vec::new();
        for alias in self.all() {
            let season = alias.kind.as_deref().and_then(season_of_type);
            match grouped.iter_mut().find(|(title, _)| *title == alias.title) {
                Some((_, seasons)) => {
                    if !seasons.contains(&season) {
                        seasons.push(season);
                    }
                }
                None => grouped.push((&alias.title, vec![season])),
            }
        }
        SeasonTitles::from_pairs(grouped.into_iter().filter_map(|(title, seasons)| {
            match seasons[..] {
                [Some(season)] => Some((title.to_string(), season)),
                _ => None,
            }
        }))
    }

    pub fn to_domain_model(&self) -> AlternativeTitles {
        AlternativeTitles {
            titles: self.all().map(|alias| alias.title.clone()).collect(),
            season_titles: self.season_titles(),
        }
    }
}

// --- Details found by ID ---

/// `movie/{id}` with `append_to_response=alternative_titles` (Kotlin: `TmdbMovieDetailsDto`).
#[derive(Debug, Clone, PartialEq)]
pub struct MovieDetails {
    pub id: String,
    pub title: String,
    pub original_title: Option<String>,
    pub release_date: Option<String>,
    pub imdb_id: Option<String>,
    pub alternative_titles: AlternativeTitlesDto,
}

pub fn movie_details(value: &Value, path: &Path) -> JsonResult<MovieDetails> {
    let (mut id, mut title, mut original_title, mut release_date, mut imdb_id) =
        (None, None, None, None, None);
    let mut alternatives = AlternativeTitlesDto::default();
    for (key, value) in object(value, path)? {
        let at = path.key(key);
        match key.as_str() {
            "id" => id = Some(string(value, &at)?),
            "title" => title = Some(string(value, &at)?),
            "original_title" => original_title = optional_string(value, &at)?,
            "release_date" => release_date = optional_string(value, &at)?,
            "imdb_id" => imdb_id = optional_string(value, &at)?,
            "alternative_titles" => {
                alternatives = nullable_or_default(value, &at, alternative_titles)?
            }
            _ => {}
        }
    }
    let absent = missing(&[("id", id.is_some()), ("title", title.is_some())]);
    require_fields(&absent, &serial_name("TmdbMovieDetailsDto"), path)?;
    Ok(MovieDetails {
        id: id.unwrap_or_default(),
        title: title.unwrap_or_default(),
        original_title,
        release_date,
        imdb_id,
        alternative_titles: alternatives,
    })
}

/// `tv/{id}` with `append_to_response=alternative_titles,external_ids`; [external_ids] is `None` when they didn't
/// come (Kotlin: `TmdbTvDetailsDto`).
#[derive(Debug, Clone, PartialEq)]
pub struct TvDetails {
    pub id: String,
    pub title: String,
    pub original_title: Option<String>,
    pub first_air_date: Option<String>,
    pub external_ids: Option<ExternalIdsDto>,
    pub alternative_titles: AlternativeTitlesDto,
}

pub fn tv_details(value: &Value, path: &Path) -> JsonResult<TvDetails> {
    let (mut id, mut title, mut original_title, mut first_air_date, mut ids) =
        (None, None, None, None, None);
    let mut alternatives = AlternativeTitlesDto::default();
    for (key, value) in object(value, path)? {
        let at = path.key(key);
        match key.as_str() {
            "id" => id = Some(string(value, &at)?),
            "name" => title = Some(string(value, &at)?),
            "original_name" => original_title = optional_string(value, &at)?,
            "first_air_date" => first_air_date = optional_string(value, &at)?,
            "external_ids" => {
                ids = match value {
                    Value::Null => None,
                    _ => Some(external_ids(value, &at)?),
                }
            }
            "alternative_titles" => {
                alternatives = nullable_or_default(value, &at, alternative_titles)?
            }
            _ => {}
        }
    }
    let absent = missing(&[("id", id.is_some()), ("name", title.is_some())]);
    require_fields(&absent, &serial_name("TmdbTvDetailsDto"), path)?;
    Ok(TvDetails {
        id: id.unwrap_or_default(),
        title: title.unwrap_or_default(),
        original_title,
        first_air_date,
        external_ids: ids,
        alternative_titles: alternatives,
    })
}

/// A field with a default: `null` gives the default (coerceInputValues).
fn nullable_or_default<T: Default>(
    value: &Value,
    path: &Path,
    read: impl FnOnce(&Value, &Path) -> JsonResult<T>,
) -> JsonResult<T> {
    match value {
        Value::Null => Ok(T::default()),
        _ => read(value, path),
    }
}

/// `movie/{id}/external_ids` and `tv/{id}/external_ids`; TMDB sends a missing IMDb ID as null or as an empty string
/// (Kotlin: `TmdbExternalIdsDto`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ExternalIdsDto {
    pub imdb_id: Option<String>,
}

pub fn external_ids(value: &Value, path: &Path) -> JsonResult<ExternalIdsDto> {
    let mut dto = ExternalIdsDto::default();
    for (key, value) in object(value, path)? {
        if key == "imdb_id" {
            dto.imdb_id = optional_string(value, &path.key(key))?;
        }
    }
    Ok(dto)
}

// --- Seasons and episode groups ---

#[derive(Debug, Clone, PartialEq)]
pub struct SeasonEpisode {
    pub name: String,
    pub episode_number: i32,
    pub season_number: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Season {
    pub season_number: i32,
    pub episodes: Vec<SeasonEpisode>,
}

fn season_episode(value: &Value, path: &Path) -> JsonResult<SeasonEpisode> {
    let (mut id, mut name, mut episode_number, mut season_number) = (None, None, None, None);
    for (key, value) in object(value, path)? {
        let at = path.key(key);
        match key.as_str() {
            "id" => id = Some(int(value, &at)?),
            "name" => name = Some(string(value, &at)?),
            "episode_number" => episode_number = Some(int(value, &at)?),
            "season_number" => season_number = Some(int(value, &at)?),
            _ => {}
        }
    }
    let absent = missing(&[
        ("id", id.is_some()),
        ("name", name.is_some()),
        ("episode_number", episode_number.is_some()),
        ("season_number", season_number.is_some()),
    ]);
    require_fields(&absent, &serial_name("TmdbSeasonEpisodeDto"), path)?;
    Ok(SeasonEpisode {
        name: name.unwrap_or_default(),
        episode_number: episode_number.unwrap_or_default(),
        season_number: season_number.unwrap_or_default(),
    })
}

/// `tv/{id}/season/{n}` (Kotlin: `TmdbSeasonDto`).
pub fn season(value: &Value, path: &Path) -> JsonResult<Season> {
    let (mut id, mut name, mut season_number) = (None, None, None);
    let mut episodes = Vec::new();
    for (key, value) in object(value, path)? {
        let at = path.key(key);
        match key.as_str() {
            "id" => id = Some(int(value, &at)?),
            "name" => name = Some(string(value, &at)?),
            "season_number" => season_number = Some(int(value, &at)?),
            "episodes" => episodes = list(value, &at, season_episode)?,
            _ => {}
        }
    }
    let absent = missing(&[
        ("id", id.is_some()),
        ("name", name.is_some()),
        ("season_number", season_number.is_some()),
    ]);
    require_fields(&absent, &serial_name("TmdbSeasonDto"), path)?;
    Ok(Season {
        season_number: season_number.unwrap_or_default(),
        episodes,
    })
}

/// An ordering listed by `tv/{id}/episode_groups` (Kotlin: `TmdbEpisodeGroupSummaryDto`).
#[derive(Debug, Clone, PartialEq)]
pub struct EpisodeGroupSummary {
    pub id: String,
    pub name: String,
    pub kind: i32,
}

fn episode_group_summary(value: &Value, path: &Path) -> JsonResult<EpisodeGroupSummary> {
    let (mut id, mut name, mut kind) = (None, None, None);
    for (key, value) in object(value, path)? {
        let at = path.key(key);
        match key.as_str() {
            "id" => id = Some(string(value, &at)?),
            "name" => name = Some(string(value, &at)?),
            "type" => kind = Some(int(value, &at)?),
            "group_count" | "episode_count" => {
                int_or(value, &at, 0)?;
            }
            _ => {}
        }
    }
    let absent = missing(&[
        ("id", id.is_some()),
        ("name", name.is_some()),
        ("type", kind.is_some()),
    ]);
    require_fields(&absent, &serial_name("TmdbEpisodeGroupSummaryDto"), path)?;
    Ok(EpisodeGroupSummary {
        id: id.unwrap_or_default(),
        name: name.unwrap_or_default(),
        kind: kind.unwrap_or_default(),
    })
}

/// `tv/{id}/episode_groups` (Kotlin: `TmdbEpisodeGroupsDto`).
pub fn episode_groups(value: &Value, path: &Path) -> JsonResult<Vec<EpisodeGroupSummary>> {
    let mut results = Vec::new();
    for (key, value) in object(value, path)? {
        if key == "results" {
            results = list(value, &path.key(key), episode_group_summary)?;
        }
    }
    Ok(results)
}

#[derive(Debug, Clone, PartialEq)]
pub struct EpisodeGroupEpisode {
    pub name: String,
    pub order: i32,
    pub season_number: i32,
    pub episode_number: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EpisodeGroupPartDto {
    pub name: String,
    pub order: i32,
    pub episodes: Vec<EpisodeGroupEpisode>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EpisodeGroupDto {
    pub name: String,
    pub parts: Vec<EpisodeGroupPartDto>,
}

fn episode_group_episode(value: &Value, path: &Path) -> JsonResult<EpisodeGroupEpisode> {
    let (mut name, mut order, mut season_number, mut episode_number) = (None, None, None, None);
    for (key, value) in object(value, path)? {
        let at = path.key(key);
        match key.as_str() {
            "name" => name = Some(string(value, &at)?),
            "order" => order = Some(int(value, &at)?),
            "season_number" => season_number = Some(int(value, &at)?),
            "episode_number" => episode_number = Some(int(value, &at)?),
            _ => {}
        }
    }
    let absent = missing(&[
        ("name", name.is_some()),
        ("order", order.is_some()),
        ("season_number", season_number.is_some()),
        ("episode_number", episode_number.is_some()),
    ]);
    require_fields(&absent, &serial_name("TmdbEpisodeGroupEpisodeDto"), path)?;
    Ok(EpisodeGroupEpisode {
        name: name.unwrap_or_default(),
        order: order.unwrap_or_default(),
        season_number: season_number.unwrap_or_default(),
        episode_number: episode_number.unwrap_or_default(),
    })
}

fn episode_group_part(value: &Value, path: &Path) -> JsonResult<EpisodeGroupPartDto> {
    let (mut name, mut order) = (None, None);
    let mut episodes = Vec::new();
    for (key, value) in object(value, path)? {
        let at = path.key(key);
        match key.as_str() {
            "name" => name = Some(string(value, &at)?),
            "order" => order = Some(int(value, &at)?),
            "episodes" => episodes = list(value, &at, episode_group_episode)?,
            _ => {}
        }
    }
    let absent = missing(&[("name", name.is_some()), ("order", order.is_some())]);
    require_fields(&absent, &serial_name("TmdbEpisodeGroupPartDto"), path)?;
    Ok(EpisodeGroupPartDto {
        name: name.unwrap_or_default(),
        order: order.unwrap_or_default(),
        episodes,
    })
}

/// `tv/episode_group/{id}`: the ordering split into its parts (Kotlin: `TmdbEpisodeGroupDto`).
pub fn episode_group(value: &Value, path: &Path) -> JsonResult<EpisodeGroupDto> {
    let (mut id, mut name, mut kind) = (None, None, None);
    let mut parts = Vec::new();
    for (key, value) in object(value, path)? {
        let at = path.key(key);
        match key.as_str() {
            "id" => id = Some(string(value, &at)?),
            "name" => name = Some(string(value, &at)?),
            "type" => kind = Some(int(value, &at)?),
            "groups" => parts = list(value, &at, episode_group_part)?,
            _ => {}
        }
    }
    let absent = missing(&[
        ("id", id.is_some()),
        ("name", name.is_some()),
        ("type", kind.is_some()),
    ]);
    require_fields(&absent, &serial_name("TmdbEpisodeGroupDto"), path)?;
    Ok(EpisodeGroupDto {
        name: name.unwrap_or_default(),
        parts,
    })
}

// --- Mapping to the domain (Kotlin: TmdbMappers.kt) ---

/// The year of a "YYYY-MM-DD" date; `None` for a blank one.
fn year_of(date: Option<&str>) -> Option<String> {
    let year = text::substring_before(date?, '-');
    (!text::trim(year).is_empty()).then(|| year.to_string())
}

fn confidence(query: &str, title: &str, original_title: &str) -> f64 {
    double::max(
        calculate_title_confidence(query, title),
        calculate_title_confidence(query, original_title),
    )
}

impl MovieItem {
    pub fn to_domain_model(&self, query: &str) -> MediaSearchResult {
        MediaSearchResult::Movie(SearchResult {
            title: self.title.clone(),
            year: year_of(self.release_date.as_deref()),
            tmdb_id: Some(self.id.clone()),
            provider: PROVIDER.to_string(),
            match_confidence: confidence(query, &self.title, &self.original_title),
            original_title: Some(self.original_title.clone()),
            ..SearchResult::default()
        })
    }
}

impl MediaItem {
    pub fn to_domain_model(&self, query: &str) -> Option<MediaSearchResult> {
        match self {
            MediaItem::Movie(movie) => Some(movie.to_domain_model(query)),
            MediaItem::TvShow(show) => Some(MediaSearchResult::TvShow(
                SearchResult {
                    title: show.title.clone(),
                    year: year_of(show.first_air_date.as_deref()),
                    tmdb_id: Some(show.id.clone()),
                    provider: PROVIDER.to_string(),
                    match_confidence: confidence(query, &show.title, &show.original_title),
                    original_title: Some(show.original_title.clone()),
                    ..SearchResult::default()
                },
                SeasonTitles::default(),
            )),
            MediaItem::Unknown => None,
        }
    }
}

/// [titles] without the record's own titles, which name it as a whole whatever season a tag gives them.
pub fn without_own_titles(
    titles: &SeasonTitles,
    title: &str,
    original_title: Option<&str>,
) -> SeasonTitles {
    SeasonTitles::from_pairs(
        titles
            .iter()
            .filter(|&(alias, _)| alias != title && Some(alias) != original_title)
            .map(|(alias, season)| (alias.to_string(), season)),
    )
}

fn non_blank(value: Option<&str>) -> Option<String> {
    value
        .filter(|value| !text::trim(value).is_empty())
        .map(str::to_string)
}

impl MovieDetails {
    pub fn to_domain_model(&self) -> MediaSearchResult {
        MediaSearchResult::Movie(SearchResult {
            title: self.title.clone(),
            year: year_of(self.release_date.as_deref()),
            imdb_id: non_blank(self.imdb_id.as_deref()),
            tmdb_id: Some(self.id.clone()),
            provider: PROVIDER.to_string(),
            match_confidence: 0.0,
            original_title: self.original_title.clone(),
            alternative_titles: self
                .alternative_titles
                .all()
                .map(|alias| alias.title.clone())
                .collect(),
        })
    }

    /// A movie's details carry its IMDb ID themselves.
    pub fn to_alias_lookup(&self) -> AliasLookup {
        AliasLookup {
            aliases: self.alternative_titles.to_domain_model(),
            external_ids: Some(ExternalIds {
                imdb_id: non_blank(self.imdb_id.as_deref()),
            }),
        }
    }
}

impl TvDetails {
    pub fn to_domain_model(&self) -> MediaSearchResult {
        MediaSearchResult::TvShow(
            SearchResult {
                title: self.title.clone(),
                year: year_of(self.first_air_date.as_deref()),
                imdb_id: self
                    .external_ids
                    .as_ref()
                    .and_then(|ids| non_blank(ids.imdb_id.as_deref())),
                tmdb_id: Some(self.id.clone()),
                provider: PROVIDER.to_string(),
                match_confidence: 0.0,
                original_title: self.original_title.clone(),
                alternative_titles: self
                    .alternative_titles
                    .all()
                    .map(|alias| alias.title.clone())
                    .collect(),
            },
            without_own_titles(
                &self.alternative_titles.season_titles(),
                &self.title,
                self.original_title.as_deref(),
            ),
        )
    }

    pub fn to_alias_lookup(&self) -> AliasLookup {
        AliasLookup {
            aliases: self.alternative_titles.to_domain_model(),
            external_ids: self
                .external_ids
                .as_ref()
                .map(ExternalIdsDto::to_domain_model),
        }
    }
}

impl ExternalIdsDto {
    pub fn to_domain_model(&self) -> ExternalIds {
        ExternalIds {
            imdb_id: non_blank(self.imdb_id.as_deref()),
        }
    }
}

impl Season {
    pub fn to_domain_model(&self, show: &CanonicalShow) -> CanonicalSeason {
        CanonicalSeason {
            show: show.clone(),
            season_number: self.season_number,
            episodes: self
                .episodes
                .iter()
                .map(|episode| CanonicalEpisode {
                    show: show.clone(),
                    season: episode.season_number,
                    episode: episode.episode_number,
                    title: episode.name.clone(),
                    last_episode: None,
                })
                .collect(),
        }
    }
}

/// TMDB numbers the types 1..7 in the order [`EpisodeGroupType::ALL`] lists them.
pub fn episode_group_type(number: i32) -> Option<EpisodeGroupType> {
    usize::try_from(number.wrapping_sub(1))
        .ok()
        .and_then(|index| EpisodeGroupType::ALL.get(index).copied())
}

impl EpisodeGroupDto {
    pub fn to_domain_model(&self, show: &CanonicalShow, kind: EpisodeGroupType) -> EpisodeGroup {
        EpisodeGroup {
            name: self.name.clone(),
            kind,
            parts: self
                .parts
                .iter()
                .map(|part| {
                    let mut episodes: Vec<&EpisodeGroupEpisode> = part.episodes.iter().collect();
                    episodes.sort_by_key(|episode| episode.order);
                    EpisodeGroupPart {
                        name: part.name.clone(),
                        order: part.order,
                        episodes: episodes
                            .into_iter()
                            .map(|episode| CanonicalEpisode {
                                show: show.clone(),
                                season: episode.season_number,
                                episode: episode.episode_number,
                                title: episode.name.clone(),
                                last_episode: None,
                            })
                            .collect(),
                    }
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::json::decode;

    #[test]
    fn season_titles_keep_titles_tagged_with_one_season_only() {
        let dto = decode(
            r#"{"titles": [
                {"title": "Arc", "type": "Season 5 Romaji"}, {"title": "Arc", "type": "season 05"},
                {"title": "Both", "type": "S2"}, {"title": "Both", "type": "S3"},
                {"title": "Whole", "type": "S4"}, {"title": "Whole", "type": null},
                {"title": "Untagged", "type": "Specials"}, {"title": "Short", "type": "Seasons 1"}],
              "results": [{"title": "Tv", "type": "S1"}]}"#,
            alternative_titles,
        )
        .unwrap();
        assert_eq!(
            dto.season_titles(),
            SeasonTitles::from_pairs([("Arc".to_string(), 5), ("Tv".to_string(), 1)])
        );
    }

    #[test]
    fn a_blank_or_dashed_date_has_no_year() {
        assert_eq!(year_of(Some("2010-07-16")), Some("2010".to_string()));
        assert_eq!(year_of(Some("2022")), Some("2022".to_string()));
        assert_eq!(year_of(Some("-01-01")), None);
        assert_eq!(year_of(Some(" ")), None);
        // U+001C is whitespace to Kotlin and U+0085 is not, unlike to Rust.
        assert_eq!(year_of(Some("\u{1C}-01-01")), None);
        assert_eq!(year_of(Some("\u{85}-01-01")), Some("\u{85}".to_string()));
        assert_eq!(year_of(None), None);
    }

    #[test]
    fn episode_group_types_are_numbered_from_one() {
        assert_eq!(
            episode_group_type(1),
            Some(EpisodeGroupType::OriginalAirDate)
        );
        assert_eq!(episode_group_type(7), Some(EpisodeGroupType::Tv));
        assert_eq!(episode_group_type(0), None);
        assert_eq!(episode_group_type(8), None);
        assert_eq!(episode_group_type(i32::MIN), None);
    }
}
