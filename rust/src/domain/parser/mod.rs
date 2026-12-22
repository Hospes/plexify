//! Reads a media file's path (Kotlin: `MediaFilenameParser`): [`episode`] reads an episode's name, [`movie`] any
//! other, and [`release_group`] and [`path_id`] add what the folders name. [`release_tags`] is the vocabulary they
//! share.

pub mod episode;
pub mod movie;
pub mod path_id;
pub mod release_group;
pub mod release_tags;

use crate::domain::model::ParsedMediaInfo;

/// Reads a media file's name. [parent] is the name of its folder, and [grandparent] of the folder above, where a
/// library keeps the show's ID tag when the file is in a season folder.
pub fn parse(filename: &str, parent: Option<&str>, grandparent: Option<&str>) -> ParsedMediaInfo {
    parse_with_latest_year(
        filename,
        parent,
        grandparent,
        release_tags::latest_release_year(),
    )
}

/// [filename] without its extension: what comes before its last dot.
fn without_extension(filename: &str) -> &str {
    filename.rsplit_once('.').map_or(filename, |(name, _)| name)
}

/// [`parse`], with the latest year a release can carry given (it follows the clock): for tests.
pub fn parse_with_latest_year(
    filename: &str,
    parent: Option<&str>,
    grandparent: Option<&str>,
    latest_year: i32,
) -> ParsedMediaInfo {
    // "君の名は。＿2016＿BluRay": the full-width underscore, as a Japanese keyboard types it, is one like any other.
    let half_width = |name: &str| name.replace('\u{FF3F}', "_");
    let filename = &half_width(filename);
    let (parent, grandparent) = (parent.map(half_width), grandparent.map(half_width));
    let (parent, grandparent) = (parent.as_deref(), grandparent.as_deref());

    let working_filename = path_id::without_id_tags(without_extension(filename));
    let parsed = match episode::parse(&working_filename, parent, latest_year) {
        Some(episode) => ParsedMediaInfo::Episode(episode),
        None => ParsedMediaInfo::Movie(movie::parse(&working_filename, latest_year)),
    };
    // Some groups sign only the release folder ("Shuumatsu no Walkure III - AniLiberty [WEB-DL 1080p HEVC]/
    // Shuumatsu_no_Walkure_III_[01]_[HEVC].mkv"). Only a known group counts there: a folder is free text.
    let folder_group = parent
        .filter(|_| parsed.release_group().is_none())
        .and_then(release_group::folder_group);
    let media_id = path_id::media_id_of(filename, &parsed, parent, grandparent);
    match parsed {
        ParsedMediaInfo::Movie(mut movie) => {
            movie.release_group = movie.release_group.or(folder_group);
            movie.media_id = media_id;
            ParsedMediaInfo::Movie(movie)
        }
        ParsedMediaInfo::Episode(mut episode) => {
            episode.release_group = episode.release_group.or(folder_group);
            episode.media_id = media_id;
            ParsedMediaInfo::Episode(episode)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_width_underscore_separates_like_any_other() {
        let parse = |name: &str| parse_with_latest_year(name, None, None, 2027);
        for (full_width, plain) in [
            ("君の名は。＿2016＿BluRay.mkv", "君の名は。_2016_BluRay.mkv"),
            ("千と千尋の神隠し＿2001.mkv", "千と千尋の神隠し_2001.mkv"),
            (
                "進撃の巨人＿S01E05＿1080p.mkv",
                "進撃の巨人_S01E05_1080p.mkv",
            ),
        ] {
            assert_eq!(parse(full_width), parse(plain));
        }
        let ParsedMediaInfo::Movie(movie) = parse("君の名は。＿2016＿BluRay.mkv") else {
            panic!("a movie");
        };
        assert_eq!(
            (movie.title.as_str(), movie.year.as_deref()),
            ("君の名は。", Some("2016"))
        );
        assert_eq!(movie.quality.as_deref(), Some("BluRay"));
    }
}
