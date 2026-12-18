//! Renders naming templates into a library path (Kotlin: `PathFormatter`). A path is returned as its segments
//! (folders, then the file), so it names the same files on every platform.

use std::sync::LazyLock;

use crate::domain::model::{CanonicalEpisode, CanonicalMovie, ParsedMediaInfo};
use crate::kotlin::pattern::{KotlinMatch, KotlinRegex};
use crate::kotlin::text;

/// The longest name of a file or folder: 255 bytes on Linux, 255 UTF-16 units on Windows. A name of 255 bytes in
/// UTF-8 is never more than 255 UTF-16 units, so one limit fits both and names are the same everywhere.
const MAX_SEGMENT_BYTES: usize = 255;
/// Placeholders cut to fit a segment, in this order.
const SHORTENED_FIRST: [&str; 2] = ["episodetitle", "cleantitle"];
const ELLIPSIS: &str = "…";
/// {version} without the release group, for a name too long to keep it. Not a placeholder: `{\w+}` can't name it.
const VERSION_WITHOUT_GROUP: &str = "version:nogroup";

/// A placeholder like `{cleantitle}` or `{season:2}`.
static PLACEHOLDER: LazyLock<KotlinRegex> =
    LazyLock::new(|| KotlinRegex::new(r"\{(\w+)(?::(\d+))?}", true));
/// An ID tag that holds one placeholder: Jellyfin's `[tmdbid-{tmdbid}]` or Plex's `{imdb-{imdbid}}`. A placeholder on
/// its own, like `{year}`, is not a tag.
static ID_TAG: LazyLock<KotlinRegex> = LazyLock::new(|| {
    KotlinRegex::new(
        r"\[[^\[\]{}]*\{(\w+)}[^\[\]{}]*]|\{[^{}]*\{(\w+)}[^{}]*}",
        false,
    )
});
/// A lone placeholder in parentheses like `({year})`, with the whitespace before it.
static PARENTHESIZED_PLACEHOLDER: LazyLock<KotlinRegex> =
    LazyLock::new(|| KotlinRegex::new(r"\s*\(\{(\w+)(?::\d+)?}\)", false));

// Characters that are invalid in file and folder names, grouped by what clean_name() makes of them.
static JOINING_SLASH: LazyLock<KotlinRegex> =
    LazyLock::new(|| KotlinRegex::new(r"(?<=\S)[/\\]+(?=\S)", false));
static SEPARATOR_CHARS: LazyLock<KotlinRegex> =
    LazyLock::new(|| KotlinRegex::new(r"[:/\\|\u0000-\u001F]", false));
static DROPPED_CHARS: LazyLock<KotlinRegex> =
    LazyLock::new(|| KotlinRegex::new(r#"[<>"?*]"#, false));
/// Two or more whitespace characters in a row, collapsed to one space in a name.
static REPEATED_SPACES: LazyLock<KotlinRegex> =
    LazyLock::new(|| KotlinRegex::new(r"\s{2,}", false));

/// Why a path can't be named; the message is Kotlin's `IllegalArgumentException` message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamingError(pub String);

/// The values of the placeholders, by lowercased name, in the order they were added (Kotlin's `LinkedHashMap`).
#[derive(Debug, Clone, Default)]
struct Placeholders(Vec<(String, String)>);

impl Placeholders {
    fn get(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }

    fn contains(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// Sets [key] to [value]; `None` removes it, as Kotlin's `put(key, null)` and the final `filterValues` do.
    fn set(&mut self, key: &str, value: Option<String>) {
        let Some(value) = value else {
            self.0.retain(|(name, _)| name != key);
            return;
        };
        match self.0.iter_mut().find(|(name, _)| name == key) {
            Some(entry) => entry.1 = value,
            None => self.0.push((key.to_string(), value)),
        }
    }

    fn with(&self, key: &str, value: String) -> Placeholders {
        let mut copy = self.clone();
        copy.set(key, Some(value));
        copy
    }
}

/// The path of a movie: its folder, then its file.
pub fn format_movie_path(
    folder_template: &str,
    file_template: &str,
    media: &CanonicalMovie,
    parsed_info: &ParsedMediaInfo,
    source_file_name: &str,
) -> Result<Vec<String>, NamingError> {
    let mut placeholders = common_placeholders(parsed_info, source_file_name);
    placeholders.set(
        "cleantitle",
        Some(clean_title(
            &media.title,
            media.tmdb_id.as_deref(),
            media.imdb_id.as_deref(),
        )?),
    );
    placeholders.set("year", media.year.map(|year| year.to_string()));
    placeholders.set("imdbid", media.imdb_id.clone());
    placeholders.set("tmdbid", media.tmdb_id.clone());
    let folder = format(folder_template, &placeholders);
    let file = format(file_template, &placeholders);
    path(vec![folder], file)
}

/// The path of an episode: its show's folder, its season's folder, then its file.
pub fn format_episode_path(
    show_folder_template: &str,
    season_folder_template: &str,
    episode_file_template: &str,
    media: &CanonicalEpisode,
    parsed_info: &ParsedMediaInfo,
    source_file_name: &str,
) -> Result<Vec<String>, NamingError> {
    let show = &media.show;
    let mut placeholders = common_placeholders(parsed_info, source_file_name);
    placeholders.set(
        "cleantitle",
        Some(clean_title(
            &show.title,
            show.tmdb_id.as_deref(),
            show.imdb_id.as_deref(),
        )?),
    );
    placeholders.set("year", show.year.map(|year| year.to_string()));
    placeholders.set("season", Some(media.season.to_string()));
    placeholders.set("episode", Some(media.episode.to_string()));
    // Composite like {version}: "-E02" closing "S01E01-E02" for a multi-episode file, else ""
    let multi_episode = media.last_episode.map_or(String::new(), |last| {
        format!("-E{}", text::pad_start(&last.to_string(), 2, '0'))
    });
    placeholders.set("multiepisode", Some(multi_episode));
    placeholders.set("episodetitle", Some(clean_name(&media.title)));
    placeholders.set("imdbid", show.imdb_id.clone());
    placeholders.set("tmdbid", show.tmdb_id.clone());
    let show_folder = format(show_folder_template, &placeholders);
    let season_folder = format(season_folder_template, &placeholders);
    let episode_file = format(episode_file_template, &placeholders);
    path(vec![show_folder, season_folder], episode_file)
}

/// The path of [folders] and [file], leaving out a folder that renders empty.
fn path(folders: Vec<String>, file: String) -> Result<Vec<String>, NamingError> {
    // E.g. a title with nothing usable in a name, and no year, version or extension to go with it.
    if file.is_empty() {
        return Err(NamingError(
            "The naming template renders an empty file name".to_string(),
        ));
    }
    let mut segments: Vec<String> = folders
        .into_iter()
        .filter(|folder| !folder.is_empty())
        .collect();
    segments.push(file);
    Ok(segments)
}

/// The placeholders every file has: {version} (closed by the release group: " - [1080p] [BluRay] [YTS]"), {version}
/// without the group, and {ext}. A group that repeats another tag is left out, so the name parses back to the same
/// tags.
fn common_placeholders(parsed_info: &ParsedMediaInfo, source_file_name: &str) -> Placeholders {
    let version_tags: Vec<&str> = [
        parsed_info.resolution(),
        parsed_info.quality(),
        parsed_info.hdr(),
        parsed_info.edition(),
    ]
    .into_iter()
    .flatten()
    .collect();
    let release_group = parsed_info
        .release_group()
        .map(|group| clean_name(&group.replace(['[', ']'], "")))
        .filter(|group| {
            group.chars().any(text::is_letter_or_digit)
                && !version_tags
                    .iter()
                    .any(|tag| text::equals_ignore_case(tag, group))
        });
    let version = |tags: &[&str]| {
        if tags.is_empty() {
            String::new()
        } else {
            format!(
                " - {}",
                tags.iter()
                    .map(|tag| format!("[{tag}]"))
                    .collect::<Vec<_>>()
                    .join(" ")
            )
        }
    };
    let mut with_group = version_tags.clone();
    if let Some(group) = &release_group {
        with_group.push(group);
    }
    let mut placeholders = Placeholders::default();
    placeholders.set("version", Some(version(&with_group)));
    placeholders.set(VERSION_WITHOUT_GROUP, Some(version(&version_tags)));
    // Kotlin's name.substringAfterLast('.', ""): "" without a dot
    placeholders.set(
        "ext",
        Some(
            source_file_name
                .rfind('.')
                .map_or(String::new(), |dot| source_file_name[dot + 1..].to_string()),
        ),
    );
    placeholders
}

/// The file or folder name [template] renders to: the template without the ID tags and parenthesized placeholders
/// that have no value, then the segment.
fn format(template: &str, placeholders: &Placeholders) -> String {
    let without_tags = ID_TAG.replace_with(template, |found| {
        let key = text::lowercase(if found.group(1).is_empty() {
            found.group(2)
        } else {
            found.group(1)
        });
        if placeholders.contains(&key) {
            found.as_str().to_string()
        } else {
            String::new()
        }
    });
    let result = PARENTHESIZED_PLACEHOLDER.replace_with(&without_tags, |found| {
        if placeholders.contains(&text::lowercase(found.group(1))) {
            found.as_str().to_string()
        } else {
            String::new()
        }
    });
    format_segment(&result, placeholders)
}

/// Renders one path segment, shortened to [`MAX_SEGMENT_BYTES`] if needed. The episode title is cut first, then the
/// title, so the S/E marker, {version} and the extension stay intact. Only when the titles are cut and the name still
/// doesn't fit does {version} lose its release group.
fn format_segment(template: &str, placeholders: &Placeholders) -> String {
    let mut uses: Vec<(String, usize)> = Vec::new();
    for found in PLACEHOLDER.find_all(template) {
        let name = text::lowercase(found.group(1));
        match uses.iter_mut().find(|(existing, _)| *existing == name) {
            Some(entry) => entry.1 += 1,
            None => uses.push((name, 1)),
        }
    }
    let uses_of = |key: &str| {
        uses.iter()
            .find(|(name, _)| name == key)
            .map(|&(_, count)| count)
    };
    let mut segment = fit_segment(template, placeholders, &uses_of);
    // Nothing before the extension (".mkv", left as "mkv" by finish_segment): the name is empty, not "mkv".
    if text::ends_with_ignore_case(template, ".{ext}")
        && Some(segment.as_str()) == placeholders.get("ext")
    {
        return String::new();
    }
    let without_group = placeholders.get(VERSION_WITHOUT_GROUP);
    if segment.len() > MAX_SEGMENT_BYTES
        && uses_of("version").is_some()
        && without_group != placeholders.get("version")
    {
        let shorter = placeholders.with("version", without_group.unwrap_or_default().to_string());
        segment = fit_segment(template, &shorter, &uses_of);
    }
    if segment.len() <= MAX_SEGMENT_BYTES {
        return segment;
    }
    // Only the template's literal text and tags are left to cut: cut the end, keeping the extension.
    let extension = placeholders
        .get("ext")
        .filter(|ext| !ext.is_empty() && segment.ends_with(&format!(".{ext}")))
        .map_or(String::new(), |ext| format!(".{ext}"));
    let body = &segment[..segment.len() - extension.len()];
    let budget = MAX_SEGMENT_BYTES as i64 - extension.len() as i64;
    finish_segment(take_utf8(body, budget)) + &extension
}

/// The segment with the placeholders of [`SHORTENED_FIRST`] cut, in that order, until it fits or they are used up.
fn fit_segment(
    template: &str,
    placeholders: &Placeholders,
    uses_of: &impl Fn(&str) -> Option<usize>,
) -> String {
    let mut values = placeholders.clone();
    let mut segment = finish_segment(&replace_placeholders(template, &values));
    for key in SHORTENED_FIRST {
        let Some(uses) = uses_of(key) else { continue };
        while segment.len() > MAX_SEGMENT_BYTES {
            let Some(value) = values
                .get(key)
                .filter(|value| !value.is_empty() && *value != ELLIPSIS)
            else {
                break;
            };
            // A placeholder used twice gives up half the excess at each place.
            let excess = (segment.len() - MAX_SEGMENT_BYTES).div_ceil(uses);
            let shortened = shorten(value, value.len() as i64 - excess as i64);
            values = values.with(key, shortened);
            segment = finish_segment(&replace_placeholders(template, &values));
        }
    }
    segment
}

/// Collapses repeated spaces and trims the ends: whitespace, trailing dots and spaces (Windows drops them from some
/// segments of a path but not others), and leading dots (a hidden name on Linux and macOS, which Plex and Jellyfin
/// skip). Both are trimmed on every platform, so the library has the same names everywhere.
fn finish_segment(segment: &str) -> String {
    let collapsed = REPEATED_SPACES.replace(segment, " ");
    let trimmed = text::trim(&collapsed).trim_end_matches(['.', ' ']);
    trimmed
        .trim_start_matches(|c: char| c == '.' || text::is_whitespace(c))
        .to_string()
}

/// [value] cut to at most [max_bytes] in UTF-8, at a word boundary if one is close, and marked with an ellipsis. With
/// no room left it is the ellipsis alone, so the separators around it don't dangle.
fn shorten(value: &str, max_bytes: i64) -> String {
    let budget = max_bytes - ELLIPSIS.len() as i64;
    if budget <= 0 {
        return ELLIPSIS.to_string();
    }
    let cut = take_utf8(value, budget);
    let at_word = if value[cut.len()..].starts_with(' ') {
        cut
    } else {
        // Kotlin's substringBeforeLast(' ', ""), kept when it is at least half the cut, in UTF-16 units
        let before_space = cut.rfind(' ').map_or("", |space| &cut[..space]);
        if text::utf16_len(before_space) >= text::utf16_len(cut) / 2 {
            before_space
        } else {
            cut
        }
    };
    let trimmed =
        at_word.trim_end_matches(|c: char| text::is_whitespace(c) || "&,;:-.…".contains(c));
    format!("{trimmed}{ELLIPSIS}")
}

/// The longest prefix of [s] that is at most [max_bytes] in UTF-8, never splitting a character.
fn take_utf8(s: &str, max_bytes: i64) -> &str {
    let mut end = 0;
    for c in s.chars() {
        if (end + c.len_utf8()) as i64 > max_bytes {
            break;
        }
        end += c.len_utf8();
    }
    &s[..end]
}

/// Replaces every placeholder with its value, zero-padded to its width (`{season:2}`); an unknown one with "".
fn replace_placeholders(template: &str, placeholders: &Placeholders) -> String {
    PLACEHOLDER.replace_with(template, |found: &KotlinMatch<'_>| {
        let key = text::lowercase(found.group(1));
        let padding = Some(found.group(2))
            .filter(|width| !width.is_empty())
            .and_then(text::to_int_or_null);
        let value = placeholders.get(&key).unwrap_or("");
        match padding {
            Some(width) => text::pad_start(value, usize::try_from(width).unwrap_or(0), '0'),
            None => value.to_string(),
        }
    })
}

/// The {cleantitle} of a movie or show. A title with nothing usable in a name is named by its ID instead ("tmdb-603",
/// else "imdb-tt0133093").
fn clean_title(
    title: &str,
    tmdb_id: Option<&str>,
    imdb_id: Option<&str>,
) -> Result<String, NamingError> {
    if !is_named_by_id(title) {
        return Ok(clean_name(title));
    }
    tmdb_id
        .map(|id| format!("tmdb-{id}"))
        .or_else(|| imdb_id.map(|id| format!("imdb-{id}")))
        .ok_or_else(|| {
            NamingError(format!(
                "The title \"{title}\" has nothing usable in a file name, and no ID to name it by"
            ))
        })
}

/// Makes a title usable in a file or folder name without joining its words. Slashes or backslashes between two words
/// become one hyphen ("Fate/Zero" → "Fate-Zero"); any other separator (":", "|", a slash with a space beside it, a
/// control character) becomes a space; ? * " < > are dropped ("M*A*S*H" → "MASH").
fn clean_name(value: &str) -> String {
    let joined = JOINING_SLASH.replace(value, "-");
    let separated = SEPARATOR_CHARS.replace(&joined, " ");
    let kept = DROPPED_CHARS.replace(&separated, "");
    text::trim(&REPEATED_SPACES.replace(&kept, " ")).to_string()
}

/// True when a movie or show [title] has nothing usable in a name ("?", "//", or dots, which finish_segment trims), so
/// its folder and files are named by its ID ("tmdb-1721501").
pub fn is_named_by_id(title: &str) -> bool {
    clean_name(title)
        .chars()
        .all(|c| c == '.' || text::is_whitespace(c))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::model::Movie;

    fn inception(year: Option<i32>) -> CanonicalMovie {
        CanonicalMovie {
            title: "Inception".to_string(),
            year,
            imdb_id: Some("tt1375666".to_string()),
            tmdb_id: Some("27205".to_string()),
        }
    }

    fn parsed() -> ParsedMediaInfo {
        ParsedMediaInfo::Movie(Movie {
            title: "inception".to_string(),
            ..Movie::default()
        })
    }

    #[test]
    fn renders_and_drops_empty_tags() {
        let path = format_movie_path(
            "{CleanTitle} ({year}) [tmdbid-{tmdbid}]",
            "{CleanTitle}.{ext}",
            &inception(None),
            &parsed(),
            "a.mkv",
        );
        assert_eq!(
            path,
            Ok(vec![
                "Inception [tmdbid-27205]".to_string(),
                "Inception.mkv".to_string()
            ])
        );
    }

    #[test]
    fn cleans_names() {
        assert_eq!(clean_name("Fate/Zero"), "Fate-Zero");
        assert_eq!(
            clean_name("Avatar: The Way of Water"),
            "Avatar The Way of Water"
        );
        assert_eq!(clean_name("M*A*S*H"), "MASH");
        assert!(is_named_by_id("?"));
        assert!(!is_named_by_id("Hack"));
    }

    #[test]
    fn an_empty_file_name_is_an_error() {
        let error = format_movie_path(
            "{CleanTitle}",
            "{year}.{ext}",
            &inception(None),
            &parsed(),
            "noext",
        );
        assert_eq!(
            error,
            Err(NamingError(
                "The naming template renders an empty file name".to_string()
            ))
        );
    }
}
