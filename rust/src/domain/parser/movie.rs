//! Reads a movie's name: what the filename parser makes of a name the episode parser doesn't read (Kotlin:
//! `MovieNameParser`).

use std::sync::LazyLock;

use regex::Regex;

use super::{release_group, release_tags};
use crate::domain::matching::similarity::normalized_title;
use crate::domain::model::Movie;

const BRACKETS: [char; 4] = ['[', ']', '(', ')'];
static YEAR_IN_BRACKETS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\[(](?:19|20)[0-9]{2}[\])]").unwrap());

/// The movie [filename] names: the file name without its extension and provider-ID tags, delimiters in place.
pub fn parse(filename: &str, latest_year: i32) -> Movie {
    // Normalize the common delimiters to spaces first, so word boundaries (\b) are reliable.
    let normalized = release_tags::CLEANUP
        .replace_all(&release_tags::with_spaces(filename), " ")
        .into_owned();

    // A leading release group ("[Judas] Suzume (2022)") is not part of the title, unless it is the title itself
    // ("[REC] (2007)").
    let without_groups = release_group::LEADING_GROUPS.replace(&normalized, "");
    let groupless = Some(title_and_year(&without_groups, latest_year))
        .filter(|(title, _)| without_groups != normalized && !title.is_empty());
    let (title, year) = groupless
        .clone()
        .unwrap_or_else(|| title_and_year(&normalized, latest_year));

    let release_group = release_group::known_group(&normalized)
        .or_else(|| release_group::leading_group(filename).filter(|_| groupless.is_some()))
        .or_else(|| {
            release_tags::VERSION_SUFFIX
                .find(filename)
                .and_then(|suffix| release_group::version_suffix_group(suffix.as_str()))
        })
        .or_else(|| release_group::scene_group_of(filename, false));

    Movie {
        title,
        year,
        resolution: release_tags::resolution_in(&normalized),
        quality: release_tags::quality_in(&normalized),
        hdr: release_tags::hdr_in(&normalized),
        release_group,
        edition: release_tags::edition_in(&normalized),
        media_id: None,
        as_episode: None,
    }
}

/// The title and year of a movie name, its delimiters already normalized to spaces.
fn title_and_year(name: &str, latest_year: i32) -> (String, Option<String>) {
    // plexify's own {version} suffix and Plex's edition tag are metadata only; dropping them keeps tags with no stop
    // word ("[Final Cut]") out of the title.
    let without_suffix = release_tags::VERSION_SUFFIX.replace(name, "");
    let mut working_title = release_tags::PLEX_EDITION_TAG
        .replace_all(&without_suffix, " ")
        .into_owned();
    let mut year = None;
    // A year ends the title, so the release tags come after it: a tag before it is a title word
    // ("Internal.Affairs.1990").
    let mut title_ends_at_year = false;

    // A year in brackets or parentheses is the most reliable.
    let bracketed = YEAR_IN_BRACKETS
        .find_iter(&working_title)
        .map(|found| {
            (
                found.range(),
                found.as_str().trim_matches(BRACKETS).to_string(),
            )
        })
        .find(|(_, bracketed_year)| release_tags::is_release_year(bracketed_year, latest_year));
    if let Some((range, bracketed_year)) = bracketed {
        year = Some(bracketed_year);
        if has_title(&working_title[..range.start]) {
            // Whatever follows is not the title: "Avatar (2009) Extended Collector's Edition"
            working_title.truncate(range.start);
            title_ends_at_year = true;
        } else {
            // Nothing before it: "(2019) Parasite 1080p"
            working_title.replace_range(range, " ");
        }
    } else {
        // Otherwise the last year before the release tags, which start at the first stop word after a year:
        // "2001.A.Space.Odyssey.1968.720p", not the "2020" in "Movie.1999.1080p.x264-2020". A year with no title
        // before it is the title ("1917.1080p"), and so is one no release can have yet.
        let years: Vec<regex::Match> = release_tags::YEAR
            .find_iter(&working_title)
            .filter(|found| {
                release_tags::is_release_year(found.as_str(), latest_year)
                    && has_title(&working_title[..found.start()])
            })
            .collect();
        let tags_start = years
            .first()
            .and_then(|first| release_tags::STOP_WORD.find_at(&working_title, first.end()))
            .map_or(working_title.len(), |tag| tag.start());
        let last_year = years.iter().rfind(|found| found.start() < tags_start);
        if let Some((start, last_year)) =
            last_year.map(|found| (found.start(), found.as_str().to_string()))
        {
            year = Some(last_year);
            working_title.truncate(start);
            title_ends_at_year = true;
        }
    }

    // A square bracket after the title ends it: a release group or the tag list ("The Witcher Sirens of the Deep
    // [AniLibria] [WEB-DLRip 1080p HEVC]"). One with nothing before it is the title ("[REC] (2007)").
    if let Some(bracket) = working_title.find('[')
        && has_title(&working_title[..bracket])
    {
        working_title.truncate(bracket);
    }

    // With no year to end it, the title ends at the first stop word.
    if !title_ends_at_year && let Some(stop_word) = release_tags::STOP_WORD.find(&working_title) {
        let start = stop_word.start();
        working_title.truncate(start);
    }

    (
        release_tags::without_delimiters(&working_title).to_lowercase(),
        year,
    )
}

/// Whether [text] holds a title: a letter or a digit, not only brackets and delimiters.
pub(super) fn has_title(text: &str) -> bool {
    !normalized_title(text).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn movie(name: &str) -> (String, Option<String>) {
        let parsed = parse(name, 2027);
        (parsed.title, parsed.year)
    }

    #[test]
    fn titles_and_years() {
        assert_eq!(
            movie("The.Matrix.1999.1080p.BluRay.x264-YTS"),
            ("the matrix".to_string(), Some("1999".to_string()))
        );
        assert_eq!(
            movie("2001.A.Space.Odyssey.1968.720p"),
            ("2001 a space odyssey".to_string(), Some("1968".to_string()))
        );
        assert_eq!(
            movie("Blade.Runner.2049.[2017].UHD"),
            ("blade runner 2049".to_string(), Some("2017".to_string()))
        );
        assert_eq!(
            movie("(2019) Parasite 1080p"),
            ("parasite".to_string(), Some("2019".to_string()))
        );
        assert_eq!(movie("1917.1080p"), ("1917".to_string(), None));
        assert_eq!(
            movie("[REC] (2007)"),
            ("rec".to_string(), Some("2007".to_string()))
        );
    }

    #[test]
    fn a_future_year_is_a_title_word() {
        assert_eq!(movie("Movie.2032.1080p"), ("movie 2032".to_string(), None));
        assert_eq!(
            parse("Movie.2028.1080p", 2028).year.as_deref(),
            Some("2028")
        );
    }
}
