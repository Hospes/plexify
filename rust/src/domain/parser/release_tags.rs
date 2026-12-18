//! The release tags a media file name carries (resolution, quality, HDR, edition), the stop words that end its title,
//! its years, and the delimiters between them (Kotlin: `ReleaseTags`).

use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::kotlin::pattern::{KotlinMatch, KotlinRegex};
use crate::kotlin::text;

fn regex(pattern: &str) -> KotlinRegex {
    KotlinRegex::new(pattern, false)
}

fn regex_ignoring_case(pattern: &str) -> KotlinRegex {
    KotlinRegex::new(pattern, true)
}

// --- Years ---
pub static YEAR: LazyLock<KotlinRegex> = LazyLock::new(|| regex(r"\b(19\d{2}|20\d{2})\b"));
/// "Show (2015)": a parenthesized year closing the show title, as in plexify's own episode names.
pub static TRAILING_YEAR: LazyLock<KotlinRegex> =
    LazyLock::new(|| regex(r"\((19\d{2}|20\d{2})\)$"));

/// The latest year a release can carry: next year's films already circulate as festival copies and screeners. A
/// later one is a title word, as in "Blade.Runner.2049.1080p". Read once per run, as Kotlin reads it once when
/// `ReleaseTags` loads, so a run that crosses New Year keeps one rule.
pub fn latest_release_year() -> i32 {
    *LATEST_RELEASE_YEAR
}

static LATEST_RELEASE_YEAR: LazyLock<i32> = LazyLock::new(|| {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    utc_year(seconds) + 1
});

/// The UTC year of a Unix time (Howard Hinnant's `civil_from_days`).
fn utc_year(unix_seconds: u64) -> i32 {
    let days = i64::try_from(unix_seconds / 86_400).unwrap_or(i64::MAX / 2) + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let year = year_of_era + era * 400 + i64::from(month_index >= 10);
    i32::try_from(year).unwrap_or(i32::MAX)
}

/// Whether a four-digit year can be a release's, given [latest] (from [`latest_release_year`]).
pub fn is_release_year(year: &str, latest: i32) -> bool {
    year.parse::<i32>().is_ok_and(|year| year <= latest)
}

// --- Tags plexify itself writes ---
/// Plex's edition tag: "Blade Runner (1982) {edition-Final Cut}".
pub static PLEX_EDITION_TAG: LazyLock<KotlinRegex> =
    LazyLock::new(|| regex_ignoring_case(r"\{edition-[^}]*}"));
/// The {version} suffix PathFormatter appends: " - [1080p] [BluRay] [Extended]".
pub static VERSION_SUFFIX: LazyLock<KotlinRegex> =
    LazyLock::new(|| regex(r"\s-\s(?:\[[^\[\]]+]\s*)+$"));

// --- Specific information to extract ---
const RESOLUTION_TAGS: [&str; 5] = ["480p", "720p", "1080p", "2160p", "4k"];
pub static RESOLUTION: LazyLock<KotlinRegex> =
    LazyLock::new(|| regex_ignoring_case(&format!(r"\b({})\b", RESOLUTION_TAGS.join("|"))));

const QUALITY_TAGS: [&str; 13] = [
    "bluray",
    "blu-ray",
    "bdrip",
    "brrip",
    "dvd",
    "dvdrip",
    "web-dl",
    "webdl",
    "web-rip",
    "webrip",
    "hdtv",
    "hdrip",
    "web-dlrip",
];
pub static QUALITY: LazyLock<KotlinRegex> =
    LazyLock::new(|| regex_ignoring_case(&format!(r"\b({})\b", QUALITY_TAGS.join("|"))));

/// Order matters: more specific variants come before shorter ones (HDR10+ before HDR10 before HDR).
const HDR_CANONICAL: [&str; 7] = ["HDR10+", "HDR10", "HDR", "DV", "DoVi", "HLG", "SDR"];
/// A trailing `\b` can't follow '+' (a non-word character), so `(?!\w)` ends it instead.
pub static HDR: LazyLock<KotlinRegex> = LazyLock::new(|| {
    let alternatives: Vec<String> = HDR_CANONICAL
        .iter()
        .map(|tag| tag.replace('+', r"\+"))
        .collect();
    regex_ignoring_case(&format!(r"\b({})(?!\w)", alternatives.join("|")))
});

/// Multi-word patterns use spaces: the parsers normalize dots and underscores to spaces before running them.
const EDITION_PATTERNS: [&str; 12] = [
    "unrated",
    "extended",
    "limited",
    "theatrical",
    "remastered",
    "redux",
    "imax",
    "directors cut",
    "director['\u{2019}]s cut",
    "special edition",
    "anniversary edition",
    "final cut",
];
pub static EDITION: LazyLock<KotlinRegex> =
    LazyLock::new(|| regex_ignoring_case(&format!(r"\b({})\b", EDITION_PATTERNS.join("|"))));
/// The apostrophes an edition name drops: "Director's Cut" → "Directors Cut".
static EDITION_APOSTROPHE: LazyLock<KotlinRegex> = LazyLock::new(|| regex("['\u{2019}]"));

/// Stop words other than resolutions and qualities: they reliably appear after the title. DV and HLG are left out
/// (too short).
const OTHER_STOP_TAGS: [&str; 20] = [
    "x264", "h264", "x265", "hevc", "xvid", "aac", "ac3", "dts", "dts-hd", "atmos", "repack",
    "proper", "internal", "remux", "uhd", "bdremux", "hdr10", "hdr", "dovi", "sdr",
];

fn stop_words() -> String {
    RESOLUTION_TAGS
        .iter()
        .chain(QUALITY_TAGS.iter())
        .chain(OTHER_STOP_TAGS.iter())
        .copied()
        .collect::<Vec<_>>()
        .join("|")
}

/// All the tags that end a title.
pub static STOP_WORD: LazyLock<KotlinRegex> =
    LazyLock::new(|| regex_ignoring_case(&format!(r"\b({})\b", stop_words())));
/// A name segment that is a release tag as a whole, hyphen included ("WEB-DL", "Blu-ray", "DTS-HD").
static WHOLE_TAG: LazyLock<KotlinRegex> =
    LazyLock::new(|| regex_ignoring_case(&format!("^({})$", stop_words())));

pub fn is_whole_tag(segment: &str) -> bool {
    WHOLE_TAG.matches(segment)
}

/// The delimiters a title is cleaned of.
pub static DELIMITER: LazyLock<KotlinRegex> = LazyLock::new(|| regex(r"[._\[\]()-]+"));
pub static CLEANUP: LazyLock<KotlinRegex> = LazyLock::new(|| regex(r"\s+"));

pub fn resolution_in(normalized_text: &str) -> Option<String> {
    RESOLUTION
        .find(normalized_text)
        .map(|found| found.as_str().to_string())
}

pub fn quality_in(normalized_text: &str) -> Option<String> {
    QUALITY
        .find(normalized_text)
        .map(|found| found.as_str().to_string())
}

pub fn hdr_in(normalized_text: &str) -> Option<String> {
    let found = HDR.find(normalized_text)?;
    let key = text::lowercase(found.as_str());
    HDR_CANONICAL
        .iter()
        .find(|tag| text::lowercase(tag) == key)
        .map(|tag| tag.to_string())
}

pub fn edition_in(normalized_text: &str) -> Option<String> {
    let found: KotlinMatch<'_> = EDITION.find(normalized_text)?;
    let without_apostrophes = EDITION_APOSTROPHE.replace(found.as_str(), "");
    let spaced = CLEANUP.replace(&without_apostrophes, " ");
    let words: Vec<String> = text::trim(&spaced)
        .split(' ')
        .map(text::capitalize)
        .collect();
    Some(words.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_year_of_known_times() {
        assert_eq!(utc_year(0), 1970);
        assert_eq!(utc_year(1_735_689_599), 2024, "2024-12-31T23:59:59Z");
        assert_eq!(utc_year(1_735_689_600), 2025, "2025-01-01T00:00:00Z");
        assert_eq!(utc_year(951_782_400), 2000, "2000-02-29T00:00:00Z");
    }

    #[test]
    fn a_year_after_the_latest_is_no_release_year() {
        assert!(is_release_year("2027", 2027));
        assert!(!is_release_year("2028", 2027));
    }

    #[test]
    fn tags_are_read_as_kotlin_reads_them() {
        assert_eq!(hdr_in("Movie 2010 HDR10+ 2160p").as_deref(), Some("HDR10+"));
        assert_eq!(hdr_in("Movie 2010 dovi").as_deref(), Some("DoVi"));
        assert_eq!(
            hdr_in("Movie 2010 \u{017F}DR").as_deref(),
            None,
            "matched, but its lowercase isn't a known tag"
        );
        assert_eq!(
            edition_in("Movie 2010 director\u{2019}s cut").as_deref(),
            Some("Directors Cut")
        );
        assert_eq!(
            edition_in("Movie 2010 director\u{2019}s  cut"),
            None,
            "the patterns have single spaces"
        );
        assert_eq!(
            resolution_in("Movie 2010 4\u{212A}").as_deref(),
            Some("4\u{212A}")
        );
        assert!(is_whole_tag("WEB-DL"));
        assert!(!is_whole_tag("WEB-DLX"));
    }
}
