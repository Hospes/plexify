//! Reads an episode's name by tiers, the first that matches winning (Kotlin: `EpisodeNameParser`): SxxExx or 1x01
//! (1), a fansub " - 01" (2a), a season marker with a [NN] episode (2), a [NN] episode with the season from the
//! folder (3) or none (4).

use std::sync::LazyLock;

use super::{release_group, release_tags};
use crate::domain::model::{Episode, NumberedSeason};
use crate::kotlin::pattern::KotlinRegex;
use crate::kotlin::text;

/// Tier 1: S01E01, s01e01, S1E1, S01.E01, S01E100, S2024E01, a revision (S01E05v2), and multi-episode files:
/// S01E01E02, S01E01-E02, S01E01-02 (group 4 holds the range suffix). The marker can start the name and be
/// followed by a tag ("S01E01[1080p]").
static EPISODE: LazyLock<KotlinRegex> = LazyLock::new(|| {
    KotlinRegex::new(
        r"(?:^|[._\-\s\[(])([Ss](\d{1,4})[._\s]?[Ee](\d{1,4})((?:-?[Ee]\d{1,4}|-\d{1,3})*))(?:v\d{1,2})?(?=[._\-\s\[\]()]|$)",
        false,
    )
});
/// Tier 1b: 1x01 / 01x01, and 1x01-02 / 1x01x02 / 1x01-1x02. The episode needs two digits ("3x3 Eyes" is a title),
/// and the season must start a token ("1920x1080" doesn't).
static CROSS_EPISODE: LazyLock<KotlinRegex> = LazyLock::new(|| {
    KotlinRegex::new(
        r"(?:^|[._\-\s\[(])((\d{1,2})[xX](\d{2,3})((?:[-xX]\d{2,3}|-\d{1,2}[xX]\d{2,3})*))(?=[._\-\s\[\]()]|$)",
        false,
    )
});
/// The numbers in a range suffix; the last one ends the range.
static RANGE_NUMBER: LazyLock<KotlinRegex> = LazyLock::new(|| KotlinRegex::new(r"\d+", false));
/// Tier 2a: fansub style "[SubsPlease] Show - 01 (1080p) [ABCD1234]", "Show - 01v2", absolute "Show - 1071". A
/// year is not an episode: neither a 19xx/20xx number nor a number with a bracketed year after it.
static DASH_EPISODE: LazyLock<KotlinRegex> = LazyLock::new(|| {
    KotlinRegex::new(
        r"\s-\s(?!(?:19|20)\d{2}(?:\D|$))(\d{1,4})(?:v\d{1,2})?(?=\s|$|[\[(])(?!.*[\[(](?:19|20)\d{2}[\])])",
        false,
    )
});
/// A season marker closing a fansub title: "Show S2", "Show Season 2", "Show 2nd Season".
static TRAILING_SEASON: LazyLock<KotlinRegex> = LazyLock::new(|| {
    KotlinRegex::new(
        r"\s(?:S(\d{1,2})|Season\s+(\d{1,2})|(\d{1,2})(?:st|nd|rd|th)\s+Season)$",
        true,
    )
});
/// A number closing a show title that may be its season: "Devil May Cry 2", "Shuumatsu no Walkure III".
static TRAILING_NUMBER: LazyLock<KotlinRegex> = LazyLock::new(|| {
    KotlinRegex::new(
        r"^(.*\p{L}.*?)\s+(\d{1,2}|II|III|IV|V|VI|VII|VIII|IX|X)$",
        true,
    )
});
const ROMAN_NUMERALS: [&str; 10] = ["i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x"];
/// Tier 2: a season marker in the normalized name: "Season 2", or a bare "S2" token as in "Gate_S2_[01]".
static SEASON_KEYWORD: LazyLock<KotlinRegex> =
    LazyLock::new(|| KotlinRegex::new(r"(?:^|\s)(?:Season\s+|S)(\d{1,2})(?:\s|$)", true));
/// Tiers 2-4: a [NN] bracket episode, 1-3 digits ("[1080p]" has letters). AniLibria marks a season's last episode
/// "[26_END]", "[26 END]" once normalized. Square brackets only: "(500) Days of Summer" is a title.
static BRACKET_EPISODE: LazyLock<KotlinRegex> =
    LazyLock::new(|| KotlinRegex::new(r"\[(\d{1,3})(?:\s+END)?]", true));
/// Tier 3: the season from the folder name ("Season 2", "S02", "Show.S2"). The marker must start a Latin word,
/// while one glued to a title in another script still counts ("進撃の巨人S2").
static SEASON_FROM_DIR: LazyLock<KotlinRegex> = LazyLock::new(|| {
    KotlinRegex::new(
        r"(?<![A-Za-z0-9])(?:Season|S)\s*(\d{1,2})(?![\p{L}\p{N}])",
        true,
    )
});
/// "Doctor.Who.2005": a bare year closing a scene show name, unless it is all of it ("1923").
static TRAILING_BARE_YEAR: LazyLock<KotlinRegex> =
    LazyLock::new(|| KotlinRegex::new(r"[._\s](19\d{2}|20\d{2})$", false));

/// The episode [working_filename] names (the file name without its extension and provider-ID tags), with the season
/// from [parent] when the name has none; `None` when no tier reads it as one.
pub fn parse(working_filename: &str, parent: Option<&str>, latest_year: i32) -> Option<Episode> {
    // Normalize once; the tier regexes run against this.
    let normalized = working_filename.replace(['.', '_'], " ");
    let leading_group = || release_group::leading_group(working_filename);
    let scene_group = || release_group::scene_group_of(working_filename, false);
    let base = EpisodeBase {
        latest_year,
        ..EpisodeBase::default()
    };

    // --- Tier 1: standard SxxExx, then 1x01 ---
    if let Some(found) = EPISODE
        .find(working_filename)
        .or_else(|| CROSS_EPISODE.find(working_filename))
    {
        let show_part = working_filename[..found.start()].trim_end_matches([' ', '-', '.', '_']);
        let bracketed_year = release_tags::TRAILING_YEAR.find(show_part);
        let bare_year = match bracketed_year {
            Some(_) => None,
            None => TRAILING_BARE_YEAR.find(show_part).filter(|year| {
                release_tags::is_release_year(year.group(1), latest_year)
                    && !clean_show_title(&show_part[..year.start()]).is_empty()
            }),
        };
        let show_year = bracketed_year.clone().or_else(|| bare_year.clone());
        let show_title = clean_show_title(
            show_year
                .as_ref()
                .map_or(show_part, |year| &show_part[..year.start()]),
        );

        // Plexify's own names: "Show (2015) - S01E13 - Episode Title - [720p] [HDTV]". The episode title is free
        // text, so metadata comes only from the show part and the {version} suffix. Without that suffix the name can
        // be another tool's, with the tags after the episode title, so the tags come from the whole name, but not
        // the edition: an episode is as likely to be titled "The Final Cut".
        let after_episode = &working_filename[found.end()..];
        let version_suffix = release_tags::VERSION_SUFFIX
            .find(after_episode)
            .map(|suffix| suffix.as_str());
        let titled_episode = text::trim_start(after_episode).starts_with("- ");
        let metadata_text = match version_suffix {
            Some(suffix) if titled_episode => format!("{show_part}{suffix}"),
            _ => working_filename.to_string(),
        };
        let edition_text = if titled_episode {
            format!("{show_part}{}", version_suffix.unwrap_or(""))
        } else {
            working_filename.to_string()
        };

        let episode = digits(found.group(3));
        // In a titled name the episode title before the tags is free text: only Sonarr's "[h264]-NTb" counts there,
        // and in plexify's own names the {version} suffix holds the group.
        let scene = if !titled_episode {
            scene_group()
        } else {
            match version_suffix {
                None => release_group::scene_group_of(working_filename, true),
                Some(suffix) => release_group::version_suffix_group(suffix),
            }
        };
        return Some(build_episode(EpisodeBase {
            show_title,
            season: Some(digits(found.group(2))),
            episode,
            last_episode: range_end(episode, found.group(4)),
            normalized: metadata_text.replace(['.', '_'], " "),
            edition_text: Some(edition_text.replace(['.', '_'], " ")),
            year: show_year.map(|year| year.group(1).to_string()),
            bare_show_year: bare_year.is_some(),
            leading_group: leading_group(),
            scene_group: scene,
            ..base
        }));
    }

    // --- Tier 2a: fansub "[Group] Show - 01 (1080p) [CRC]"; the season from the title, else the folder ---
    // Dots stay: "Show - 12.5" is a recap special, not episode 12.
    let dash_text = working_filename.replace('_', " ");
    if let Some(found) = DASH_EPISODE.find(&dash_text) {
        let mut show_part =
            text::trim(&release_group::LEADING_GROUPS.replace(&dash_text[..found.start()], ""))
                .to_string();
        let season_in_title = TRAILING_SEASON.find(&show_part).map(|season| {
            let number = [season.group(1), season.group(2), season.group(3)]
                .into_iter()
                .find(|group| !group.is_empty());
            (season.start(), number.map(digits))
        });
        if let Some((start, _)) = season_in_title {
            show_part = text::trim_end(&show_part[..start]).to_string();
        }
        let show_year = release_tags::TRAILING_YEAR
            .find(&show_part)
            .map(|year| (year.start(), year.group(1).to_string()));
        if let Some((start, _)) = &show_year {
            show_part.truncate(*start);
        }

        let show_title = clean_show_title(&show_part);
        let numbered_season = if season_in_title.is_none() {
            numbered_season(&show_title)
        } else {
            None
        };
        return Some(build_episode(EpisodeBase {
            season: season_in_title
                .and_then(|(_, number)| number)
                .or_else(|| season_from_dir(parent)),
            episode: digits(found.group(1)),
            normalized,
            year: show_year.map(|(_, year)| year),
            leading_group: leading_group(),
            scene_group: scene_group(),
            numbered_season,
            show_title,
            ..base
        }));
    }

    // --- Tier 2: a "Season N" / "SN" marker in the name, and a [NN] bracket episode after it ---
    if let Some(keyword) = SEASON_KEYWORD.find(&normalized) {
        let season = digits(keyword.group(1));
        let after_season = &normalized[keyword.end()..];
        if let Some(bracket) = BRACKET_EPISODE.find(after_season) {
            let show_title = clean_show_title(&normalized[..keyword.start()]);
            let episode = digits(bracket.group(1));
            return Some(build_episode(EpisodeBase {
                show_title,
                season: Some(season),
                episode,
                leading_group: leading_group(),
                scene_group: scene_group(),
                normalized,
                ..base
            }));
        }
    }

    // --- Tiers 3 & 4: a bracket episode [NN] ---
    if let Some(bracket) = BRACKET_EPISODE.find(&normalized) {
        let show_title = clean_show_title(&normalized[..bracket.start()]);
        let episode = digits(bracket.group(1));
        let numbered_season = numbered_season(&show_title);
        return Some(build_episode(EpisodeBase {
            show_title,
            // Tier 3: the season from the folder name; none when there is none (tier 4)
            season: season_from_dir(parent),
            episode,
            leading_group: leading_group(),
            scene_group: scene_group(),
            numbered_season,
            normalized,
            ..base
        }));
    }

    // No tier matched: a movie's name
    None
}

/// A number of up to four ASCII digits, as Kotlin's `toInt()` reads a group of `\d`.
fn digits(number: &str) -> i32 {
    number.parse().expect("a group of ASCII digits")
}

fn season_from_dir(parent: Option<&str>) -> Option<i32> {
    SEASON_FROM_DIR
        .find(parent?)
        .map(|found| digits(found.group(1)))
}

/// The end of a multi-episode range suffix ("E02", "-E02", "-02", "x02", "-1x02"); `None` unless it is past the first
/// episode.
fn range_end(first_episode: i32, range_suffix: &str) -> Option<i32> {
    let last = RANGE_NUMBER
        .find_all(range_suffix)
        .last()
        .map(|number| digits(number.as_str()))?;
    (last > first_episode).then_some(last)
}

/// The show title without its closing number, and the number as a season ("Devil May Cry 2" is Devil May Cry season
/// 2); `None` when it has none, or only the number ("86"). Season 0 is specials, never a sequel, and a number right
/// after another is a fraction or a range ("Ranma 1-2" is Ranma ½), not a season.
fn numbered_season(show_title: &str) -> Option<NumberedSeason> {
    let found = TRAILING_NUMBER.find(show_title)?;
    let title = found.group(1);
    let number = text::lowercase(found.group(2));
    let arabic = number
        .parse::<i32>()
        .ok()
        .filter(|_| number.chars().all(|c| c.is_ascii_digit()));
    if arabic.is_some()
        && text::substring_after_last(title, ' ')
            .chars()
            .all(text::is_digit)
    {
        return None;
    }
    let roman = || {
        ROMAN_NUMERALS
            .iter()
            .position(|numeral| *numeral == number)
            .map_or(0, |index| index as i32 + 1)
    };
    let season = arabic.unwrap_or_else(roman);
    (season >= 1).then(|| NumberedSeason {
        show_title: text::lowercase(title),
        season,
    })
}

/// A show title without leading release group tags ("[SubsPlease] Show") and delimiters.
fn clean_show_title(raw_title: &str) -> String {
    let without_groups = release_group::LEADING_GROUPS.replace(raw_title, " ");
    let spaced = release_tags::DELIMITER.replace(&without_groups, " ");
    text::trim(&release_tags::CLEANUP.replace(&spaced, " ")).to_string()
}

/// What an episode is built from (Kotlin: `buildEpisode`'s parameters).
#[derive(Default)]
struct EpisodeBase {
    show_title: String,
    season: Option<i32>,
    episode: i32,
    /// The text tags are read from. Metadata extractors must run on normalized text: '_' is a word character, so
    /// `\b` never matches between '_' and a tag like "720p".
    normalized: String,
    /// The text the edition is read from; `normalized` when `None`.
    edition_text: Option<String>,
    last_episode: Option<i32>,
    year: Option<String>,
    bare_show_year: bool,
    leading_group: Option<String>,
    scene_group: Option<String>,
    numbered_season: Option<NumberedSeason>,
    latest_year: i32,
}

fn build_episode(base: EpisodeBase) -> Episode {
    let normalized = &base.normalized;
    let year = base
        .year
        .or_else(|| episode_year(normalized, &base.show_title, base.latest_year));
    Episode {
        show_title: text::lowercase(&base.show_title),
        season: base.season,
        episode: base.episode,
        last_episode: base.last_episode,
        year,
        resolution: release_tags::resolution_in(normalized),
        quality: release_tags::quality_in(normalized),
        hdr: release_tags::hdr_in(normalized),
        release_group: release_group::known_group(normalized)
            .or(base.leading_group)
            .or(base.scene_group),
        edition: release_tags::edition_in(base.edition_text.as_deref().unwrap_or(normalized)),
        bare_show_year: base.bare_show_year,
        numbered_season: base.numbered_season,
        media_id: None,
    }
}

/// The first year outside the show's own title: "1923.S01E01" has none (the show premiered in 2022),
/// "The.Boys.S03E01.2022" has 2022.
fn episode_year(normalized: &str, show_title: &str, latest_year: i32) -> Option<String> {
    let title_words: Vec<&str> = show_title.split(' ').collect();
    release_tags::YEAR
        .find_all(normalized)
        .into_iter()
        .map(|year| year.as_str())
        .find(|year| {
            !title_words.contains(year) && release_tags::is_release_year(year, latest_year)
        })
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn episode(name: &str, parent: Option<&str>) -> Episode {
        parse(name, parent, 2027).unwrap_or_else(|| panic!("{name} is an episode"))
    }

    #[test]
    fn tiers() {
        let standard = episode("Breaking.Bad.S01E01.Pilot.1080p.BluRay", None);
        assert_eq!(
            (
                standard.show_title.as_str(),
                standard.season,
                standard.episode
            ),
            ("breaking bad", Some(1), 1)
        );
        let fansub = episode("[SubsPlease] Show S2 - 05 (1080p) [ABCD1234]", None);
        assert_eq!(
            (fansub.show_title.as_str(), fansub.season, fansub.episode),
            ("show", Some(2), 5)
        );
        let keyword = episode("Some_Anime_Season_2_[01]_[HEVC]", None);
        assert_eq!((keyword.season, keyword.episode), (Some(2), 1));
        let from_folder = episode("Dungeon.Meshi.[13].[1080p]", Some("Season 2"));
        assert_eq!((from_folder.season, from_folder.episode), (Some(2), 13));
        assert_eq!(parse("The.Matrix.1999.1080p", None, 2027), None);
    }

    #[test]
    fn bare_years_depend_on_the_latest_release_year() {
        assert_eq!(
            episode("Show.2027.S01E01", None).year.as_deref(),
            Some("2027")
        );
        let future = episode("Show.2028.S01E01", None);
        assert_eq!(
            (future.show_title.as_str(), future.year),
            ("show 2028", None)
        );
        assert_eq!(
            parse("Show.2028.S01E01", None, 2028)
                .and_then(|e| e.year)
                .as_deref(),
            Some("2028")
        );
    }

    #[test]
    fn numbered_seasons() {
        let numbered = |title: &str| numbered_season(title).map(|n| (n.show_title, n.season));
        assert_eq!(
            numbered("Devil May Cry 2"),
            Some(("devil may cry".to_string(), 2))
        );
        assert_eq!(
            numbered("Shuumatsu no Walkure III"),
            Some(("shuumatsu no walkure".to_string(), 3))
        );
        assert_eq!(numbered("86"), None);
        assert_eq!(numbered("Ranma 1 2"), None);
        assert_eq!(numbered("Show 0"), None);
    }
}
