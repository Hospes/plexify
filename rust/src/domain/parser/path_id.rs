//! The movie or show ID a path names (Kotlin: `PathIdReader`): an ID tag in the file name or in a folder that names
//! the file's own title, else a title plexify named by its ID.

use std::sync::LazyLock;

use super::release_tags;
use crate::domain::model::{Database, MediaId, ParsedMediaInfo};
use crate::kotlin::pattern::KotlinRegex;
use crate::kotlin::text;

/// Provider-ID tags: the `[tmdbid-27205]` / `{imdb-tt1375666}` forms the templates write, `[imdbid-tt1375666]` from
/// libraries made by 0.5.1 or earlier, and the `{tmdb-27205}` / `[tmdbid=27205]` forms Plex and Jellyfin also read.
/// Never part of the title.
static PROVIDER_ID_TAG: LazyLock<KotlinRegex> =
    LazyLock::new(|| KotlinRegex::new(r"[\[{](?:tmdb|imdb|tvdb)(?:id)?[-=][^\]}]*[\]}]", true));
/// The TMDB or IMDb ID in such a tag, for looking the media up by it. TVDB IDs are not looked up.
static TMDB_ID_TAG: LazyLock<KotlinRegex> =
    LazyLock::new(|| KotlinRegex::new(r"[\[{]tmdb(?:id)?[-=](\d+)[\]}]", true));
static IMDB_ID_TAG: LazyLock<KotlinRegex> =
    LazyLock::new(|| KotlinRegex::new(r"[\[{]imdb(?:id)?[-=](tt\d+)[\]}]", true));
/// A title named by its ID, as plexify names one with nothing usable: "tmdb-1721501 (2026) - [1080p]". Exactly that
/// spelling, followed by the year, a tag, " - " or nothing.
static ID_TITLE: LazyLock<KotlinRegex> = LazyLock::new(|| {
    KotlinRegex::new(
        r"^(?:tmdb-(\d+)|imdb-(tt\d+))(?=\s\((?:19|20)\d{2}\)|\s[\[{]|\s-\s|$)",
        false,
    )
});
/// A season folder in a library ("Season 01", "Specials"): the show folder above it may hold the show's ID tag.
static SEASON_FOLDER: LazyLock<KotlinRegex> =
    LazyLock::new(|| KotlinRegex::new(r"^(?:Season\s*\d{1,4}|Specials)$", true));

/// [name] without its provider-ID tags, which are never part of the title.
pub fn without_id_tags(name: &str) -> String {
    PROVIDER_ID_TAG.replace(name, " ")
}

/// The ID the path of [filename] names, read as [parsed]. [parent] is the name of its folder, and [grandparent] of
/// the folder above, which is an episode's show folder when the file is in a season folder.
pub fn media_id_of(
    filename: &str,
    parsed: &ParsedMediaInfo,
    parent: Option<&str>,
    grandparent: Option<&str>,
) -> Option<MediaId> {
    let in_season_folder = parent.is_some_and(|parent| SEASON_FOLDER.matches(parent));
    let show_dir =
        grandparent.filter(|_| matches!(parsed, ParsedMediaInfo::Episode(_)) && in_season_folder);
    let title = parsed.title();
    let own_folders: Vec<&str> = [parent, show_dir]
        .into_iter()
        .flatten()
        .filter(|folder| names_title(folder, title))
        .collect();
    media_id_in(text::substring_before_last(filename, '.'), &own_folders)
}

/// Whether [folder_name] is the folder of the movie or show [title] names: the same title once its tags and closing
/// year are dropped. A title PathFormatter shortened ("…") only needs to agree up to where the shorter one is cut.
fn names_title(folder_name: &str, title: &str) -> bool {
    let without_tags =
        release_tags::PLEX_EDITION_TAG.replace(&PROVIDER_ID_TAG.replace(folder_name, " "), " ");
    let folder_title = release_tags::TRAILING_YEAR.replace(text::trim(&without_tags), "");
    let comparable = |s: &str| -> String {
        text::lowercase(s)
            .chars()
            .filter(|&c| text::is_letter_or_digit(c) || c == '…')
            .collect()
    };
    let (folder, file) = (comparable(&folder_title), comparable(title));
    if !folder.contains('…') && !file.contains('…') {
        return !folder.is_empty() && folder == file;
    }
    let (folder_cut, file_cut) = (
        text::substring_before(&folder, '…'),
        text::substring_before(&file, '…'),
    );
    // Kotlin's sortedBy { it.length } is stable: the folder's comes first when both are as long.
    let (shorter, longer) = if file_cut.chars().count() < folder_cut.chars().count() {
        (file_cut, folder_cut)
    } else {
        (folder_cut, file_cut)
    };
    !shorter.is_empty() && longer.starts_with(shorter)
}

/// The ID a path names: an ID tag in the file name, else in its own folders, nearest first, a TMDB tag before an IMDb
/// one; else a file named by its title's ID ("tmdb-1721501 (2026)"). When the title is such an ID, so is a tag's ID
/// (`from_title`): there is no title to check the record by.
fn media_id_in(name: &str, folder_names: &[&str]) -> Option<MediaId> {
    let id_title = ID_TITLE.find(name);
    let from_title = id_title.is_some();
    for segment in std::iter::once(name).chain(folder_names.iter().copied()) {
        if let Some(found) = TMDB_ID_TAG.find(segment) {
            return Some(MediaId {
                database: Database::Tmdb,
                id: found.group(1).to_string(),
                from_title,
            });
        }
        if let Some(found) = IMDB_ID_TAG.find(segment) {
            return Some(MediaId {
                database: Database::Imdb,
                id: text::lowercase(found.group(1)),
                from_title,
            });
        }
    }
    let id_title = id_title?;
    let (tmdb_id, imdb_id) = (id_title.group(1), id_title.group(2));
    Some(if tmdb_id.is_empty() {
        MediaId {
            database: Database::Imdb,
            id: imdb_id.to_string(),
            from_title: true,
        }
    } else {
        MediaId {
            database: Database::Tmdb,
            id: tmdb_id.to_string(),
            from_title: true,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_titles_match_by_letters_and_digits() {
        assert!(names_title("Inception (2010) [tmdbid-27205]", "inception"));
        assert!(!names_title(
            "Breaking Bad (2008) [tmdbid-1396]",
            "el camino a breaking bad movie"
        ));
        assert!(names_title(
            "A Very Long Title That Was C…",
            "a very long title that was cut here"
        ));
        assert!(
            !names_title("(2010)", "x"),
            "an empty folder title names nothing"
        );
    }

    #[test]
    fn ids_in_names_and_titles() {
        let tag = media_id_in("Movie (2010) {imdb-TT0133093}", &[]).expect("an IMDb tag");
        assert_eq!(
            (tag.database, tag.id.as_str(), tag.from_title),
            (Database::Imdb, "tt0133093", false)
        );
        let title =
            media_id_in("tmdb-1721501 (2026) - [1080p]", &[]).expect("a title named by its ID");
        assert_eq!(
            (title.database, title.id.as_str(), title.from_title),
            (Database::Tmdb, "1721501", true)
        );
        // Each tag becomes one space, next to the spaces that were around it.
        assert_eq!(
            without_id_tags("Movie [tmdbid-1] {imdb-tt2} [tvdb=3]"),
            format!("Movie{}", " ".repeat(6))
        );
    }
}
