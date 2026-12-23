//! Reads an episode's name by tiers, the first that matches winning (Kotlin: `EpisodeNameParser`): SxxExx or 1x01
//! (1), a fansub " - 01" (2a), a season marker with a [NN] episode (2), a [NN] episode with the season from the
//! folder (3) or none (4).

use std::sync::LazyLock;

use regex::Regex;

use super::{movie, path_id, release_group, release_tags};
use crate::domain::model::{Episode, NumberedSeason};

/// Tier 1: S01E01, s01e01, S1E1, S01.E01, S01E100, S2024E01, a revision (S01E05v2), and multi-episode files:
/// S01E01E02, S01E01-E02, S01E01-02 (group 4 holds the range suffix). The marker can start the name and be
/// followed by a tag ("S01E01[1080p]").
static EPISODE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
    fancy_regex::Regex::new(
        r"(?:^|[._\-[:space:]\[(])([Ss]([0-9]{1,4})[._[:space:]]?[Ee]([0-9]{1,4})((?:-?[Ee][0-9]{1,4}|-[0-9]{1,3})*))(?:v[0-9]{1,2})?(?=[._\-[:space:]\[\]()]|$)",
    )
    .unwrap()
});
/// Tier 1b: 1x01 / 01x01, and 1x01-02 / 1x01x02 / 1x01-1x02. The episode needs two digits ("3x3 Eyes" is a title),
/// and the season must start a token ("1920x1080" doesn't).
static CROSS_EPISODE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
    fancy_regex::Regex::new(
        r"(?:^|[._\-[:space:]\[(])(([0-9]{1,2})[xX]([0-9]{2,3})((?:[-xX][0-9]{2,3}|-[0-9]{1,2}[xX][0-9]{2,3})*))(?=[._\-[:space:]\[\]()]|$)",
    )
    .unwrap()
});
/// The numbers in a range suffix; the last one ends the range.
static RANGE_NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[0-9]+").unwrap());
/// Tier 2a: fansub style "[SubsPlease] Show - 01 (1080p) [ABCD1234]", "Show - 01v2", absolute "Show - 1071". A
/// year is not an episode: neither a 19xx/20xx number nor a number with a bracketed year after it.
static DASH_EPISODE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
    fancy_regex::Regex::new(
        r"[[:space:]]-[[:space:]](?!(?:19|20)[0-9]{2}(?:[^0-9]|$))([0-9]{1,4})(?:v[0-9]{1,2})?(?=[[:space:]]|$|[\[(])(?!.*[\[(](?:19|20)[0-9]{2}[\])])",
    )
    .unwrap()
});
/// A season marker closing a fansub title: "Show S2", "Show Season 2", "Show 2nd Season".
static TRAILING_SEASON: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)[[:space:]](?:S([0-9]{1,2})|Season[[:space:]]+([0-9]{1,2})|([0-9]{1,2})(?:st|nd|rd|th)[[:space:]]+Season)$",
    )
    .unwrap()
});
/// A number closing a show title that may be its season: "Devil May Cry 2", "Shuumatsu no Walkure III".
static TRAILING_NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(.*\p{L}.*?)[[:space:]]+([0-9]{1,2}|II|III|IV|V|VI|VII|VIII|IX|X)$").unwrap()
});
const ROMAN_NUMERALS: [&str; 10] = ["i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x"];
/// Tier 2: a season marker in the normalized name: "Season 2", or a bare "S2" token as in "Gate_S2_[01]".
static SEASON_KEYWORD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[[:space:]])(?:Season[[:space:]]+|S)([0-9]{1,2})(?:[[:space:]]|$)")
        .unwrap()
});
/// Tiers 2-4: a [NN] bracket episode, 1-3 digits ("[1080p]" has letters). AniLibria marks a season's last episode
/// "[26_END]", "[26 END]" once normalized. Square brackets only: "(500) Days of Summer" is a title.
static BRACKET_EPISODE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\[([0-9]{1,3})([[:space:]]+END)?]").unwrap());
/// A year in round brackets, as it closes a movie's title: "[02] The Bourne Supremacy (2004)".
static YEAR_IN_PARENTHESES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\(((?:19|20)[0-9]{2})\)").unwrap());
/// Tier 3: the season from the folder name ("Season 2", "S02", "Show.S2"). The marker must start a Latin word,
/// while one glued to a title in another script still counts ("進撃の巨人S2").
static SEASON_FROM_DIR: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
    fancy_regex::Regex::new(
        r"(?i)(?<![A-Za-z0-9])(?:Season|S)[[:space:]]*([0-9]{1,2})(?![\p{L}\p{N}])",
    )
    .unwrap()
});
/// "Doctor.Who.2005": a bare year closing a scene show name, unless it is all of it ("1923").
static TRAILING_BARE_YEAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[._[:space:]](19[0-9]{2}|20[0-9]{2})$").unwrap());

/// The episode [working_filename] names (the file name without its extension and provider-ID tags), with the season
/// from [parent] when the name has none; `None` when no tier reads it as one.
pub fn parse(working_filename: &str, parent: Option<&str>, latest_year: i32) -> Option<Episode> {
    // Normalize once; the tier regexes run against this.
    let normalized = release_tags::with_spaces(working_filename);
    let leading_group = || release_group::leading_group(working_filename);
    let scene_group = || release_group::scene_group_of(working_filename, false);
    let base = EpisodeBase {
        latest_year,
        ..EpisodeBase::default()
    };

    // --- Tier 1: standard SxxExx, then 1x01 ---
    if let Some(found) = EPISODE
        .captures(working_filename)
        .ok()
        .flatten()
        .or_else(|| CROSS_EPISODE.captures(working_filename).ok().flatten())
    {
        let marker = found.get(0)?.range();
        let show_part = working_filename[..marker.start].trim_end_matches([' ', '-', '.', '_']);
        let bracketed_year = trailing_year(&release_tags::TRAILING_YEAR, show_part);
        let bare_year = match bracketed_year {
            Some(_) => None,
            None => trailing_year(&TRAILING_BARE_YEAR, show_part).filter(|(title, year)| {
                release_tags::is_release_year(year, latest_year)
                    && !clean_show_title(title).is_empty()
            }),
        };
        let show_year = bracketed_year.or(bare_year);
        let show_title = clean_show_title(show_year.map_or(show_part, |(title, _)| title));

        // Plexify's own names: "Show (2015) - S01E13 - Episode Title - [720p] [HDTV]". The episode title is free
        // text, so metadata comes only from the show part and the {version} suffix. Without that suffix the name can
        // be another tool's, with the tags after the episode title, so the tags come from the whole name, but not
        // the edition: an episode is as likely to be titled "The Final Cut".
        let after_episode = &working_filename[marker.end..];
        let version_suffix = release_tags::VERSION_SUFFIX
            .find(after_episode)
            .map(|suffix| suffix.as_str());
        let titled_episode = after_episode.trim_start().starts_with("- ");
        let metadata_text = match version_suffix {
            Some(suffix) if titled_episode => format!("{show_part}{suffix}"),
            _ => working_filename.to_string(),
        };
        let edition_text = if titled_episode {
            format!("{show_part}{}", version_suffix.unwrap_or(""))
        } else {
            working_filename.to_string()
        };

        let episode = digits(&found[3]);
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
            season: Some(digits(&found[2])),
            episode,
            last_episode: range_end(episode, &found[4]),
            normalized: release_tags::with_spaces(&metadata_text),
            edition_text: Some(release_tags::with_spaces(&edition_text)),
            year: show_year.map(|(_, year)| year.to_string()),
            bare_show_year: bare_year.is_some(),
            leading_group: leading_group(),
            scene_group: scene,
            ..base
        }));
    }

    // --- Tier 2a: fansub "[Group] Show - 01 (1080p) [CRC]"; the season from the title, else the folder ---
    // Dots stay: "Show - 12.5" is a recap special, not episode 12.
    let dash_text = working_filename.replace('_', " ");
    if let Some(found) = DASH_EPISODE.captures(dash_text.as_str()).ok().flatten() {
        let before = &dash_text[..found.get(0)?.start()];
        let without_groups = release_group::LEADING_GROUPS.replace(before, "");
        let mut show_part = without_groups.trim();
        let season_in_title = TRAILING_SEASON.captures(show_part).and_then(|season| {
            let number = season.iter().skip(1).flatten().next()?;
            Some((season.get(0)?.start(), digits(number.as_str())))
        });
        if let Some((start, _)) = season_in_title {
            show_part = show_part[..start].trim_end();
        }
        let show_year = trailing_year(&release_tags::TRAILING_YEAR, show_part);
        if let Some((title, _)) = show_year {
            show_part = title;
        }

        let show_title = clean_show_title(show_part);
        let numbered_season = if season_in_title.is_none() {
            numbered_season(&show_title)
        } else {
            None
        };
        return Some(build_episode(EpisodeBase {
            season: season_in_title
                .map(|(_, number)| number)
                .or_else(|| season_from_dir(parent)),
            episode: digits(&found[1]),
            normalized,
            year: show_year.map(|(_, year)| year.to_string()),
            leading_group: leading_group(),
            scene_group: scene_group(),
            numbered_season,
            show_title,
            ..base
        }));
    }

    // --- Tier 2: a "Season N" / "SN" marker in the name, and a [NN] bracket episode after it ---
    if let Some(keyword) = SEASON_KEYWORD.captures(&normalized) {
        let season = digits(&keyword[1]);
        let marker = keyword.get(0)?.range();
        if let Some(bracket) = BRACKET_EPISODE.captures(&normalized[marker.end..]) {
            let show_title = clean_show_title(&normalized[..marker.start]);
            let episode = digits(&bracket[1]);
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
    if let Some(bracket) = BRACKET_EPISODE.captures(&normalized) {
        let show_title = clean_show_title(&normalized[..bracket.get(0)?.start()]);
        let episode = digits(&bracket[1]);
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

/// Whether the number [episode] was read from in [working_filename] may be a movie's place in a collection: only
/// bracket tags before it, and a title and a year after it ("[02] The Bourne Supremacy (2004)"). Most episodes have
/// their show's title before the number ("Overlord [02] [1080p]"), or no title at all ("[02]"), or are in a season
/// folder. Kotlin reads every such name as an episode's.
pub fn may_number_a_movie(
    episode: &Episode,
    working_filename: &str,
    parent: Option<&str>,
    latest_year: i32,
) -> bool {
    if episode.season.is_some() || parent.is_some_and(path_id::is_season_folder) {
        return false;
    }
    let normalized = release_tags::with_spaces(working_filename);
    let Some(number) = BRACKET_EPISODE.captures(&normalized) else {
        return false;
    };
    // The movie reader drops the same leading tags, and the number with them.
    let (Some(marker), Some(leading_tags)) = (
        number.get(0),
        release_group::LEADING_GROUPS.find(&normalized),
    ) else {
        return false;
    };
    let closes_season = number.get(2).is_some();
    // "[01] Overlord (2015) [05]": the second number is the episode
    let has_another = BRACKET_EPISODE.is_match(&normalized[marker.end()..]);
    if leading_tags.end() < marker.end() || closes_season || has_another {
        return false;
    }
    let after_tags = &normalized[leading_tags.end()..];
    // "[02] - [1080p] (2004)": a tag the movie reader wouldn't drop
    let first = after_tags
        .chars()
        .find(|&c| c == '[' || c.is_alphanumeric());
    if first == Some('[') {
        return false;
    }
    YEAR_IN_PARENTHESES
        .captures_iter(after_tags)
        .find(|year| release_tags::is_release_year(&year[1], latest_year))
        .and_then(|year| year.get(0))
        .is_some_and(|year| movie::has_title(&after_tags[..year.start()]))
}

/// The title before the year that closes [text], and the year: [pattern] holds the year in its group.
fn trailing_year<'t>(pattern: &Regex, text: &'t str) -> Option<(&'t str, &'t str)> {
    let found = pattern.captures(text)?;
    Some((&text[..found.get(0)?.start()], found.get(1)?.as_str()))
}

/// The number a group of up to four ASCII digits holds.
fn digits(number: &str) -> i32 {
    number.parse().expect("a group of ASCII digits")
}

fn season_from_dir(parent: Option<&str>) -> Option<i32> {
    let found = SEASON_FROM_DIR.captures(parent?).ok()??;
    Some(digits(&found[1]))
}

/// The end of a multi-episode range suffix ("E02", "-E02", "-02", "x02", "-1x02"); `None` unless it is past the first
/// episode.
fn range_end(first_episode: i32, range_suffix: &str) -> Option<i32> {
    let last = digits(RANGE_NUMBER.find_iter(range_suffix).last()?.as_str());
    (last > first_episode).then_some(last)
}

/// The show title without its closing number, and the number as a season ("Devil May Cry 2" is Devil May Cry season
/// 2); `None` when it has none, or only the number ("86"). Season 0 is specials, never a sequel, and a number right
/// after another is a fraction or a range ("Ranma 1-2" is Ranma ½), not a season.
fn numbered_season(show_title: &str) -> Option<NumberedSeason> {
    let found = TRAILING_NUMBER.captures(show_title)?;
    let (title, number) = (&found[1], &found[2]);
    let season = match number.parse::<i32>() {
        Ok(number) => {
            let last_word = title.rsplit(' ').next()?;
            if last_word.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            number
        }
        Err(_) => {
            let index = ROMAN_NUMERALS
                .iter()
                .position(|numeral| numeral.eq_ignore_ascii_case(number))?;
            index as i32 + 1
        }
    };
    (season >= 1).then(|| NumberedSeason {
        show_title: title.to_lowercase(),
        season,
    })
}

/// A show title without leading release group tags ("[SubsPlease] Show") and delimiters.
fn clean_show_title(raw_title: &str) -> String {
    release_tags::without_delimiters(&release_group::LEADING_GROUPS.replace(raw_title, " "))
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
        show_title: base.show_title.to_lowercase(),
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
        .find_iter(normalized)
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
