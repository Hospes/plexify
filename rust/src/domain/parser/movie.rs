//! Reads a movie's name: what the filename parser makes of a name the episode parser doesn't read (Kotlin:
//! `MovieNameParser`).

use std::sync::LazyLock;

use super::{release_group, release_tags};
use crate::domain::model::Movie;
use crate::kotlin::pattern::KotlinRegex;
use crate::kotlin::text;

static YEAR_IN_BRACKETS: LazyLock<KotlinRegex> =
    LazyLock::new(|| KotlinRegex::new(r"[\[(](19\d{2}|20\d{2})[\])]", false));

/// The movie [filename] names: the file name without its extension and provider-ID tags, delimiters in place.
pub fn parse(filename: &str, latest_year: i32) -> Movie {
    // Normalize the common delimiters to spaces first, so word boundaries (\b) are reliable.
    let normalized = release_tags::CLEANUP.replace(&filename.replace(['.', '_'], " "), " ");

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
    }
}

/// The title and year of a movie name, its delimiters already normalized to spaces.
fn title_and_year(name: &str, latest_year: i32) -> (String, Option<String>) {
    // plexify's own {version} suffix and Plex's edition tag are metadata only; dropping them keeps tags with no stop
    // word ("[Final Cut]") out of the title.
    let mut working_title = release_tags::PLEX_EDITION_TAG
        .replace(&release_tags::VERSION_SUFFIX.replace(name, ""), " ");
    let mut year = None;
    // A year ends the title, so the release tags come after it: a tag before it is a title word
    // ("Internal.Affairs.1990").
    let mut title_ends_at_year = false;

    // A year in brackets or parentheses is the most reliable.
    let bracketed = YEAR_IN_BRACKETS
        .find_all(&working_title)
        .into_iter()
        .find(|found| release_tags::is_release_year(found.group(1), latest_year))
        .map(|found| (found.start(), found.end(), found.group(1).to_string()));
    if let Some((start, end, bracketed_year)) = bracketed {
        year = Some(bracketed_year);
        if working_title[..start].chars().any(text::is_letter_or_digit) {
            // Whatever follows is not the title: "Avatar (2009) Extended Collector's Edition"
            working_title.truncate(start);
            title_ends_at_year = true;
        } else {
            // Nothing before it: "(2019) Parasite 1080p"
            working_title.replace_range(start..end, " ");
        }
    } else {
        // Otherwise the last year before the release tags, which start at the first stop word after a year:
        // "2001.A.Space.Odyssey.1968.720p", not the "2020" in "Movie.1999.1080p.x264-2020". A year with no title
        // before it is the title ("1917.1080p"), and so is one no release can have yet.
        let years: Vec<(usize, usize, String)> = release_tags::YEAR
            .find_all(&working_title)
            .into_iter()
            .filter(|found| {
                release_tags::is_release_year(found.as_str(), latest_year)
                    && working_title[..found.start()]
                        .chars()
                        .any(text::is_letter_or_digit)
            })
            .map(|found| (found.start(), found.end(), found.as_str().to_string()))
            .collect();
        let tags_start = years
            .first()
            .and_then(|&(_, first_end, _)| {
                release_tags::STOP_WORD.find_from(&working_title, first_end)
            })
            .map_or(working_title.len(), |tag| tag.start());
        if let Some((start, _, last_year)) = years
            .iter()
            .rev()
            .find(|(start, _, _)| *start < tags_start)
            .cloned()
        {
            year = Some(last_year);
            working_title.truncate(start);
            title_ends_at_year = true;
        }
    }

    // A square bracket after the title ends it: a release group or the tag list ("The Witcher Sirens of the Deep
    // [AniLibria] [WEB-DLRip 1080p HEVC]"). One with nothing before it is the title ("[REC] (2007)").
    if let Some(bracket) = working_title.find('[')
        && bracket > 0
        && working_title[..bracket]
            .chars()
            .any(text::is_letter_or_digit)
    {
        working_title.truncate(bracket);
    }

    // With no year to end it, the title ends at the first stop word.
    if !title_ends_at_year && let Some(stop_word) = release_tags::STOP_WORD.find(&working_title) {
        let start = stop_word.start();
        working_title.truncate(start);
    }

    let spaced = release_tags::DELIMITER.replace(&working_title, " ");
    let clean_title = text::trim(&release_tags::CLEANUP.replace(&spaced, " ")).to_string();
    (text::lowercase(&clean_title), year)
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
