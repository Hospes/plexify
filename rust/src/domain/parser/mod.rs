//! Reads a media file's path (Kotlin: `MediaFilenameParser`): [`episode`] reads an episode's name, [`movie`] any
//! other, and [`release_group`] and [`path_id`] add what the folders name. [`release_tags`] is the vocabulary they
//! share.

pub mod episode;
pub mod movie;
pub mod path_id;
pub mod release_group;
pub mod release_tags;

use crate::domain::model::{Movie, ParsedMediaInfo};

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
    let working_filename = path_id::without_id_tags(without_extension(filename));
    let with_folders = |parsed| with_folder_names(parsed, filename, parent, grandparent);
    let Some(episode) = episode::parse(&working_filename, parent, latest_year) else {
        let movie = movie::parse(&working_filename, latest_year);
        return with_folders(ParsedMediaInfo::Movie(movie));
    };
    let numbers_a_movie =
        episode::may_number_a_movie(&episode, &working_filename, parent, latest_year);
    let as_episode = with_folders(ParsedMediaInfo::Episode(episode));
    match as_episode {
        ParsedMediaInfo::Episode(episode) if numbers_a_movie => {
            with_folders(ParsedMediaInfo::Movie(Movie {
                as_episode: Some(Box::new(episode)),
                ..movie::parse(&working_filename, latest_year)
            }))
        }
        _ => as_episode,
    }
}

/// [parsed], the name of [filename], with the release group and the ID its folders name.
fn with_folder_names(
    parsed: ParsedMediaInfo,
    filename: &str,
    parent: Option<&str>,
    grandparent: Option<&str>,
) -> ParsedMediaInfo {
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

    fn movie(name: &str) -> Movie {
        match parse_with_latest_year(name, None, None, 2027) {
            ParsedMediaInfo::Movie(movie) => movie,
            ParsedMediaInfo::Episode(_) => panic!("{name} is a movie"),
        }
    }

    #[test]
    fn a_full_width_underscore_separates_the_year_and_the_tags() {
        let your_name = movie("君の名は。＿2016＿BluRay.mkv");
        assert_eq!(
            (your_name.title.as_str(), your_name.year.as_deref()),
            ("君の名は。", Some("2016"))
        );
        assert_eq!(your_name.quality.as_deref(), Some("BluRay"));
        assert_eq!(
            movie("千と千尋の神隠し＿2001.mkv").year.as_deref(),
            Some("2001")
        );
    }

    #[test]
    fn a_bracketed_number_before_a_title_and_a_year_is_a_movies_place_in_a_collection() {
        let supremacy = movie("[02] The Bourne Supremacy (2004) BDRip 1080p.mkv");
        assert_eq!(
            (supremacy.title.as_str(), supremacy.year.as_deref()),
            ("the bourne supremacy", Some("2004"))
        );
        assert_eq!(supremacy.quality.as_deref(), Some("BDRip"));
        assert_eq!(supremacy.release_group, None, "the number is no group");
        let as_episode = supremacy.as_episode.expect("it may be an episode");
        assert_eq!(
            (as_episode.show_title.as_str(), as_episode.episode),
            ("", 2)
        );
        assert_eq!(movie("The Bourne Supremacy (2004).mkv").as_episode, None);

        // What the folder names is the episode's too
        let in_folder = parse_with_latest_year(
            "[12] Overlord (2015) [tmdbid-64196].mkv",
            Some("Overlord [AniLibria]"),
            None,
            2027,
        );
        let ParsedMediaInfo::Movie(in_folder) = in_folder else {
            panic!("a movie, or an episode")
        };
        let as_episode = in_folder.as_episode.expect("it may be an episode");
        assert_eq!(as_episode.release_group.as_deref(), Some("AniLibria"));
        assert_eq!(as_episode.media_id, in_folder.media_id);
        assert!(as_episode.media_id.is_some());
        for (name, title, year) in [
            ("[02]_300_(2006).mkv", "300", "2006"),
            (
                "[02] The Bourne Supremacy [Extended] (2004).mkv",
                "the bourne supremacy",
                "2004",
            ),
            ("[02] [Group] Your Name (2016).mkv", "your name", "2016"),
            ("[03] Борн (Ultimatum) (2007).mkv", "борн ultimatum", "2007"),
            (
                "[Group] [04] Jason Bourne (2016).mkv",
                "jason bourne",
                "2016",
            ),
        ] {
            let parsed = movie(name);
            assert_eq!(
                (parsed.title.as_str(), parsed.year.as_deref()),
                (title, Some(year)),
                "{name}"
            );
        }
    }

    #[test]
    fn any_other_bracketed_number_is_an_episode() {
        for (name, parent, show_title, season, number) in [
            // The show's title before the number
            ("Overlord [02] [1080p].mkv", None, "overlord", None, 2),
            (
                "[AniLibria] Overlord [03] (2015).mkv",
                None,
                "overlord",
                None,
                3,
            ),
            (
                "Fruits Basket (2019) [05] [1080p].mkv",
                None,
                "fruits basket 2019",
                None,
                5,
            ),
            (
                "Overlord [02] The Journey (2004).mkv",
                None,
                "overlord",
                None,
                2,
            ),
            // A season's last episode, or a second number
            ("[26_END] Overlord (2015).mkv", None, "", None, 26),
            ("[01] Overlord (2015) [05] [1080p].mkv", None, "", None, 1),
            // Not a tag before the number: the movie reader would keep it in the title
            ("- [02] Your Name (2016).mkv", None, "", None, 2),
            // No title, or no year in round brackets, after it
            ("[02].mkv", None, "", None, 2),
            ("[02] (2004).mkv", None, "", None, 2),
            ("[02] The Journey.mkv", None, "", None, 2),
            ("[02] The Journey 2004.mkv", None, "", None, 2),
            ("[02] The Journey [2004].mkv", None, "", None, 2),
            ("[02] The Journey (2093).mkv", None, "", None, 2),
            ("[02] [1080p] (2004).mkv", None, "", None, 2),
            ("[02] - [1080p] (2004).mkv", None, "", None, 2),
            // A season folder holds episodes
            (
                "[02] The Journey (2004).mkv",
                Some("Overlord S2"),
                "",
                Some(2),
                2,
            ),
            ("[02] The Journey (2004).mkv", Some("Specials"), "", None, 2),
            (
                "[02] The Journey (2004).mkv",
                Some("Season 1"),
                "",
                Some(1),
                2,
            ),
        ] {
            let ParsedMediaInfo::Episode(parsed) = parse_with_latest_year(name, parent, None, 2027)
            else {
                panic!("{name} is an episode")
            };
            assert_eq!(
                (parsed.show_title.as_str(), parsed.season, parsed.episode),
                (show_title, season, number),
                "{name}"
            );
        }
    }

    /// The group goes into the library's file name, so it must stay as the release writes it.
    #[test]
    fn a_full_width_underscore_stays_in_a_release_group() {
        let group = |name: &str| {
            parse_with_latest_year(name, None, None, 2027)
                .release_group()
                .map(str::to_string)
        };
        assert_eq!(
            group("Inception (2010) [tmdbid-27205] - [1080p] [A＿B].mkv").as_deref(),
            Some("A＿B")
        );
        assert_eq!(
            group("[桜都＿字幕] Sousou no Frieren - 01 (1080p).mkv").as_deref(),
            Some("桜都＿字幕")
        );
        assert_eq!(
            group("君の名は。＿2016＿1080p＿x264-YTS.mkv").as_deref(),
            Some("YTS")
        );
    }
}
