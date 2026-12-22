//! The release tags a media file name carries (resolution, quality, HDR, edition), the stop words that end its title,
//! its years, and the delimiters between them (Kotlin: `ReleaseTags`).
//!
//! Digits, word characters and spaces in the patterns of this module and its siblings are ASCII (`[0-9]`,
//! `[[:word:]]`, `[[:space:]]`): release tags are, and `\d` would let a digit of another script into a number. `\b`
//! goes by letters of any script, so a tag glued to a Cyrillic or Japanese title isn't one.

use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

use regex::Regex;

// --- Years ---
pub static YEAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(19[0-9]{2}|20[0-9]{2})\b").unwrap());
/// "Show (2015)": a parenthesized year closing the show title, as in plexify's own episode names.
pub static TRAILING_YEAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\((19[0-9]{2}|20[0-9]{2})\)$").unwrap());

/// The latest year a release can carry: next year's films already circulate as festival copies and screeners. A
/// later one is a title word, as in "Blade.Runner.2049.1080p". Read once per run, so a run that crosses New Year keeps
/// one rule.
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
pub static PLEX_EDITION_TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\{edition-[^}]*}").unwrap());
/// The {version} suffix PathFormatter appends: " - [1080p] [BluRay] [Extended]".
pub static VERSION_SUFFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[[:space:]]-[[:space:]](?:\[[^\[\]]+][[:space:]]*)+$").unwrap());

// --- Specific information to extract ---
const RESOLUTION_TAGS: [&str; 5] = ["480p", "720p", "1080p", "2160p", "4k"];
pub static RESOLUTION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"(?i)\b({})\b", RESOLUTION_TAGS.join("|"))).unwrap());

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
pub static QUALITY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"(?i)\b({})\b", QUALITY_TAGS.join("|"))).unwrap());

/// Order matters: more specific variants come before shorter ones (HDR10+ before HDR10 before HDR).
const HDR_CANONICAL: [&str; 7] = ["HDR10+", "HDR10", "HDR", "DV", "DoVi", "HLG", "SDR"];
/// A trailing `\b` can't follow '+' (a non-word character), so `(?![[:word:]])` ends it instead.
pub static HDR: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
    let alternatives: Vec<String> = HDR_CANONICAL
        .iter()
        .map(|tag| tag.replace('+', r"\+"))
        .collect();
    fancy_regex::Regex::new(&format!(
        r"(?i)\b({})(?![[:word:]])",
        alternatives.join("|")
    ))
    .unwrap()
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
pub static EDITION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"(?i)\b({})\b", EDITION_PATTERNS.join("|"))).unwrap());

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
pub static STOP_WORD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"(?i)\b({})\b", stop_words())).unwrap());
/// A name segment that is a release tag as a whole, hyphen included ("WEB-DL", "Blu-ray", "DTS-HD").
static WHOLE_TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"(?i)^({})$", stop_words())).unwrap());

pub fn is_whole_tag(segment: &str) -> bool {
    WHOLE_TAG.is_match(segment)
}

/// The delimiters a title is cleaned of.
pub static DELIMITER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[._\[\]()-]+").unwrap());
pub static CLEANUP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[[:space:]]+").unwrap());

/// [text] with its dots and underscores as spaces, for the patterns that go by `\b`: "_" is part of a word there. So is
/// the full-width "＿" a Japanese keyboard types ("君の名は。＿2016＿BluRay"), which becomes a full-width space. Each
/// space is as long as what it replaces, in bytes, so a position in the result is the same one in [text].
pub fn with_spaces(text: &str) -> String {
    text.replace(['.', '_'], " ").replace('＿', "\u{3000}")
}

/// [text] with its delimiters and runs of spaces as single spaces, and none at the ends.
pub fn without_delimiters(text: &str) -> String {
    let spaced = DELIMITER.replace_all(text, " ");
    CLEANUP.replace_all(&spaced, " ").trim().to_string()
}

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
    let found = HDR.find(normalized_text).ok()??;
    HDR_CANONICAL
        .iter()
        .find(|tag| tag.eq_ignore_ascii_case(found.as_str()))
        .map(|tag| tag.to_string())
}

/// The edition, as a name writes it: without apostrophes ("director's cut" → "Directors Cut").
pub fn edition_in(normalized_text: &str) -> Option<String> {
    let found = EDITION.find(normalized_text)?;
    let without_apostrophes = found.as_str().replace(['\'', '\u{2019}'], "");
    let words: Vec<String> = without_apostrophes
        .split_whitespace()
        .map(capitalize)
        .collect();
    Some(words.join(" "))
}

/// The word with its first letter in upper case: "cut" → "Cut".
fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or(String::new(), |first| {
        first.to_uppercase().chain(chars).collect()
    })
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
    fn spaces_keep_every_position() {
        let text = "君の名は。＿2016＿Blu.Ray_x264";
        let spaced = with_spaces(text);
        assert_eq!(spaced.len(), text.len());
        assert_eq!(
            YEAR.find(&spaced).map(|year| &text[year.range()]),
            Some("2016")
        );
    }

    #[test]
    fn a_year_after_the_latest_is_no_release_year() {
        assert!(is_release_year("2027", 2027));
        assert!(!is_release_year("2028", 2027));
    }

    #[test]
    fn tags_are_read_in_their_own_spelling() {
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
