//! TMDB's responses, with the fields Plexify uses (Kotlin: `data/tmdb/dto/`), and what it makes of them (Kotlin:
//! `TmdbMappers.kt`). A field that is no `Option` and has no default must be there, or the whole response fails.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::data::AliasLookup;
use crate::domain::matching::similarity::calculate_title_confidence;
use crate::domain::model::{
    AlternativeTitles, CanonicalEpisode, CanonicalSeason, CanonicalShow, EpisodeGroup,
    EpisodeGroupPart, EpisodeGroupType, ExternalIds, MediaSearchResult, SearchResult, SeasonTitles,
};
use crate::kotlin::double;

const PROVIDER: &str = "TMDb";

/// Reads `null` as the default, which `#[serde(default)]` alone gives only a missing field.
fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::deserialize(deserializer)?.unwrap_or_default())
}

// --- Search results ---

/// `search/multi`, `search/movie` and `tv/{id}/episode_groups`: a list under "results".
#[derive(Debug, Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
pub struct Results<T> {
    #[serde(default, deserialize_with = "null_as_default")]
    pub results: Vec<T>,
}

/// A movie of a search or a find.
#[derive(Debug, PartialEq, Deserialize)]
pub struct MovieItem {
    pub id: u64,
    pub title: String,
    pub original_title: String,
    pub release_date: Option<String>,
}

/// A show of a search or a find.
#[derive(Debug, PartialEq, Deserialize)]
pub struct TvItem {
    pub id: u64,
    pub name: String,
    pub original_name: String,
    pub first_air_date: Option<String>,
}

/// An item of `search/multi`, told apart by its `media_type`. A person, or anything else, is `Other`: also an item
/// without a `media_type`, which serde's own tagged enums would fail the whole search for.
#[derive(Debug, PartialEq, Deserialize)]
#[serde(try_from = "Value")]
pub enum MediaItem {
    Movie(MovieItem),
    TvShow(TvItem),
    Other,
}

impl TryFrom<Value> for MediaItem {
    type Error = serde_json::Error;

    fn try_from(item: Value) -> Result<MediaItem, serde_json::Error> {
        match item["media_type"].as_str() {
            Some("movie") => MovieItem::deserialize(item).map(MediaItem::Movie),
            Some("tv") => TvItem::deserialize(item).map(MediaItem::TvShow),
            _ => Ok(MediaItem::Other),
        }
    }
}

/// `find/{external_id}`: the movies and shows another database's ID names.
#[derive(Debug, Deserialize)]
pub struct FindResponse {
    #[serde(default, deserialize_with = "null_as_default")]
    pub movie_results: Vec<MovieItem>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub tv_results: Vec<TvItem>,
}

// --- Alternative titles ---

#[derive(Debug, Deserialize)]
pub struct AlternativeTitle {
    pub title: String,
    #[serde(rename = "type")]
    pub kind: Option<String>,
}

/// `movie/{id}/alternative_titles` lists them under "titles", `tv/{id}/alternative_titles` under "results".
#[derive(Debug, Default, Deserialize)]
pub struct AlternativeTitlesDto {
    #[serde(default, deserialize_with = "null_as_default")]
    pub titles: Vec<AlternativeTitle>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub results: Vec<AlternativeTitle>,
}

/// "Season 5", "Season 5 Romaji", "S3"; not "Specials" or "Shortened title".
static SEASON_TYPE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(?:season|s)[[:space:]]*0*([0-9]{1,3})\b").unwrap());

fn season_of_type(kind: &str) -> Option<i32> {
    SEASON_TYPE.captures(kind)?[1].parse().ok()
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

/// `movie/{id}` with `append_to_response=alternative_titles`.
#[derive(Debug, Deserialize)]
pub struct MovieDetails {
    pub id: u64,
    pub title: String,
    pub original_title: Option<String>,
    pub release_date: Option<String>,
    pub imdb_id: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub alternative_titles: AlternativeTitlesDto,
}

/// `tv/{id}` with `append_to_response=alternative_titles,external_ids`; [external_ids] is `None` when they didn't
/// come.
#[derive(Debug, Deserialize)]
pub struct TvDetails {
    pub id: u64,
    pub name: String,
    pub original_name: Option<String>,
    pub first_air_date: Option<String>,
    pub external_ids: Option<ExternalIdsDto>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub alternative_titles: AlternativeTitlesDto,
}

/// `movie/{id}/external_ids` and `tv/{id}/external_ids`; TMDB sends a missing IMDb ID as null or as an empty string.
#[derive(Debug, Deserialize)]
pub struct ExternalIdsDto {
    pub imdb_id: Option<String>,
}

// --- Seasons and episode groups ---

/// `tv/{id}/season/{n}`.
#[derive(Debug, Deserialize)]
pub struct Season {
    pub season_number: i32,
    #[serde(default, deserialize_with = "null_as_default")]
    pub episodes: Vec<SeasonEpisode>,
}

#[derive(Debug, Deserialize)]
pub struct SeasonEpisode {
    pub name: String,
    pub episode_number: i32,
    pub season_number: i32,
}

/// An ordering listed by `tv/{id}/episode_groups`.
#[derive(Debug, Deserialize)]
pub struct EpisodeGroupSummary {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: i32,
}

/// `tv/episode_group/{id}`: the ordering split into its parts.
#[derive(Debug, Deserialize)]
pub struct EpisodeGroupDto {
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub groups: Vec<EpisodeGroupPartDto>,
}

#[derive(Debug, Deserialize)]
pub struct EpisodeGroupPartDto {
    pub name: String,
    pub order: i32,
    #[serde(default, deserialize_with = "null_as_default")]
    pub episodes: Vec<EpisodeGroupEpisode>,
}

#[derive(Debug, Deserialize)]
pub struct EpisodeGroupEpisode {
    pub name: String,
    pub order: i32,
    pub season_number: i32,
    pub episode_number: i32,
}

// --- Mapping to the domain (Kotlin: TmdbMappers.kt) ---

/// The year of a "YYYY-MM-DD" date; `None` for a blank one.
fn year_of(date: Option<&str>) -> Option<String> {
    let year = date?.split('-').next()?;
    (!year.trim().is_empty()).then(|| year.to_string())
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
            tmdb_id: Some(self.id.to_string()),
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
                    title: show.name.clone(),
                    year: year_of(show.first_air_date.as_deref()),
                    tmdb_id: Some(show.id.to_string()),
                    provider: PROVIDER.to_string(),
                    match_confidence: confidence(query, &show.name, &show.original_name),
                    original_title: Some(show.original_name.clone()),
                    ..SearchResult::default()
                },
                SeasonTitles::default(),
            )),
            MediaItem::Other => None,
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
        .filter(|value| !value.trim().is_empty())
        .map(str::to_string)
}

impl MovieDetails {
    pub fn to_domain_model(&self) -> MediaSearchResult {
        MediaSearchResult::Movie(SearchResult {
            title: self.title.clone(),
            year: year_of(self.release_date.as_deref()),
            imdb_id: non_blank(self.imdb_id.as_deref()),
            tmdb_id: Some(self.id.to_string()),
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
                title: self.name.clone(),
                year: year_of(self.first_air_date.as_deref()),
                imdb_id: self
                    .external_ids
                    .as_ref()
                    .and_then(|ids| non_blank(ids.imdb_id.as_deref())),
                tmdb_id: Some(self.id.to_string()),
                provider: PROVIDER.to_string(),
                match_confidence: 0.0,
                original_title: self.original_name.clone(),
                alternative_titles: self
                    .alternative_titles
                    .all()
                    .map(|alias| alias.title.clone())
                    .collect(),
            },
            without_own_titles(
                &self.alternative_titles.season_titles(),
                &self.name,
                self.original_name.as_deref(),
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
                .groups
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
    use std::fmt::Debug;

    use serde::de::DeserializeOwned;
    use serde_json::json;

    use super::*;

    #[test]
    fn season_titles_keep_titles_tagged_with_one_season_only() {
        let dto: AlternativeTitlesDto = serde_json::from_str(
            r#"{"titles": [
                {"title": "Arc", "type": "Season 5 Romaji"}, {"title": "Arc", "type": "season 05"},
                {"title": "Both", "type": "S2"}, {"title": "Both", "type": "S3"},
                {"title": "Whole", "type": "S4"}, {"title": "Whole", "type": null},
                {"title": "Untagged", "type": "Specials"}, {"title": "Short", "type": "Seasons 1"}],
              "results": [{"title": "Tv", "type": "S1"}]}"#,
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

    #[test]
    fn a_search_skips_an_item_that_is_no_movie_or_show() {
        let found: Results<MediaItem> = serde_json::from_str(
            r#"{"page": 1, "results": [
                {"id": 1, "name": "Someone", "media_type": "person"},
                {"id": 2, "title": "No type"}, {"id": 3, "title": "Null type", "media_type": null},
                {"id": 5, "title": "New type", "original_title": "New type", "media_type": "collection"},
                {"id": 4, "name": "Show", "original_name": "Original", "media_type": "tv", "first_air_date": ""}]}"#,
        )
        .unwrap();
        let show = MediaItem::TvShow(TvItem {
            id: 4,
            name: "Show".to_string(),
            original_name: "Original".to_string(),
            first_air_date: Some(String::new()),
        });
        assert_eq!(
            found.results,
            [
                MediaItem::Other,
                MediaItem::Other,
                MediaItem::Other,
                MediaItem::Other,
                show
            ]
        );
    }

    #[test]
    fn a_search_with_a_movie_that_has_no_title_fails() {
        let found: Result<Results<MediaItem>, _> = serde_json::from_str(
            r#"{"results": [{"id": 1, "original_title": "A", "media_type": "movie"}]}"#,
        );
        assert!(
            found
                .unwrap_err()
                .to_string()
                .contains("missing field `title`")
        );
    }

    #[test]
    fn a_missing_or_null_list_is_empty() {
        for body in ["{}", r#"{"results": null}"#, r#"{"results": []}"#] {
            let found: Results<MovieItem> = serde_json::from_str(body).unwrap();
            assert_eq!(found.results, [], "{body}");
        }
        for body in [
            r#"{"id": 1, "title": "A"}"#,
            r#"{"id": 1, "title": "A", "alternative_titles": null}"#,
            r#"{"id": 1, "title": "A", "alternative_titles": {"titles": null}}"#,
        ] {
            let movie: MovieDetails = serde_json::from_str(body).unwrap();
            assert_eq!(movie.alternative_titles.all().count(), 0, "{body}");
        }
    }

    /// The first text or number in [value].
    fn first_text(value: &Value) -> String {
        match value {
            Value::Object(fields) => first_text(fields.values().next().expect("a field")),
            Value::Array(items) => first_text(&items[0]),
            Value::String(text) => text.clone(),
            other => other.to_string(),
        }
    }

    /// Reads [body], which has every field of `T`, then without each field and with a null for it: only the
    /// [required] ones may fail it. Each value must show up in what was read, so no field has a wrong name.
    fn check_fields<T: DeserializeOwned + Debug>(body: Value, required: &[&str]) {
        let read = |body: &Value| serde_json::from_value::<T>(body.clone());
        let whole = format!("{:?}", read(&body).expect("the whole body is read"));
        let fields = body.as_object().expect("an object");
        for (name, value) in fields {
            assert!(
                whole.contains(&first_text(value)),
                "{name} isn't read: {whole}"
            );
            let mut missing = body.clone();
            missing.as_object_mut().expect("an object").remove(name);
            let mut null = body.clone();
            null[name] = Value::Null;
            for damaged in [missing, null] {
                let failed = read(&damaged).is_err();
                assert_eq!(failed, required.contains(&name.as_str()), "{damaged}");
            }
        }
    }

    #[test]
    fn only_a_required_field_may_not_be_missing_or_null() {
        check_fields::<MovieItem>(
            json!({"id": 11, "title": "A", "original_title": "B", "release_date": "2010"}),
            &["id", "title", "original_title"],
        );
        let show = json!({"id": 11, "name": "A", "original_name": "B", "first_air_date": "2010"});
        check_fields::<TvItem>(show.clone(), &["id", "name", "original_name"]);
        check_fields::<Results<TvItem>>(json!({"results": [show]}), &[]);
        check_fields::<FindResponse>(
            json!({
                "movie_results": [{"id": 101, "title": "Movie", "original_title": "B"}],
                "tv_results": [{"id": 202, "name": "Show", "original_name": "B"}],
            }),
            &[],
        );
        check_fields::<AlternativeTitle>(json!({"title": "A", "type": "Season 2"}), &["title"]);
        let alias = |title: &str| json!([{"title": title}]);
        check_fields::<AlternativeTitlesDto>(
            json!({"titles": alias("One"), "results": alias("Two")}),
            &[],
        );
        check_fields::<MovieDetails>(
            json!({
                "id": 11, "title": "A", "original_title": "B", "release_date": "2010", "imdb_id": "tt1",
                "alternative_titles": {"titles": alias("One")},
            }),
            &["id", "title"],
        );
        check_fields::<TvDetails>(
            json!({
                "id": 11, "name": "A", "original_name": "B", "first_air_date": "2010",
                "external_ids": {"imdb_id": "tt1"}, "alternative_titles": {"results": alias("One")},
            }),
            &["id", "name"],
        );
        check_fields::<ExternalIdsDto>(json!({"imdb_id": "tt1"}), &[]);
        let episode = json!({"name": "Pilot", "episode_number": 12, "season_number": 34});
        check_fields::<SeasonEpisode>(
            episode.clone(),
            &["name", "episode_number", "season_number"],
        );
        check_fields::<Season>(
            json!({"season_number": 56, "episodes": [episode]}),
            &["season_number"],
        );
        check_fields::<EpisodeGroupSummary>(
            json!({"id": "5ab", "name": "Order", "type": 6}),
            &["id", "name", "type"],
        );
        let episode =
            json!({"name": "Pilot", "order": 12, "season_number": 34, "episode_number": 56});
        check_fields::<EpisodeGroupEpisode>(
            episode.clone(),
            &["name", "order", "season_number", "episode_number"],
        );
        let part = json!({"name": "Part", "order": 78, "episodes": [episode]});
        check_fields::<EpisodeGroupPartDto>(part.clone(), &["name", "order"]);
        check_fields::<EpisodeGroupDto>(json!({"name": "Order", "groups": [part]}), &["name"]);
    }
}
