//! How the pipeline searches and what the run keeps (Kotlin: `NumberedSeasonTest`, `SeasonFromTitleTest`,
//! `ShowYearSearchTest`, `MovieYearSearchTest`, `MetadataRepositoryCacheTest` and `MetadataRepositoryTest`, scenario
//! for scenario).

mod processor;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use plexify::core::processor::Overrides;
use plexify::core::repository::MetadataRepository;
use plexify::data::tmdb::{
    HttpRequest, HttpResponse, Source, TmdbCredentials, TmdbHttp, TmdbProvider, TmdbTimeouts,
    Transport, TransportError,
};
use plexify::data::{ErrorKind, MetadataError};
use plexify::domain::matching::similarity::calculate_title_confidence;
use plexify::domain::metadata_service::MetadataService;
use plexify::domain::model::{
    CanonicalMovie, CanonicalShow, Database, MediaId, MediaSearchResult, SearchResult, SeasonTitles,
};
use plexify::domain::naming::strategy::NamingStrategy;
use plexify::logging::Log;
use processor::{
    FakeTmdb, Options, ProcessorRun, SharedTmdb, ShowExtras, movie_result, movie_result_with,
    run_processor, show_result, show_result_with,
};

/// Runs the processor over [fake], which the test keeps to read what it was asked.
fn run(fake: &Rc<FakeTmdb>, file_names: &[&str], options: Options) -> ProcessorRun {
    run_processor(Box::new(SharedTmdb(Rc::clone(fake))), file_names, options)
}

fn with_season(season: i32) -> Options {
    Options {
        overrides: Overrides {
            season: Some(season),
            ..Overrides::default()
        },
        ..Options::default()
    }
}

fn with_year(year: &str) -> Options {
    Options {
        overrides: Overrides {
            year: Some(year.to_string()),
            ..Overrides::default()
        },
        ..Options::default()
    }
}

fn by_title(pairs: Vec<(&str, Vec<MediaSearchResult>)>) -> Vec<(String, Vec<MediaSearchResult>)> {
    pairs
        .into_iter()
        .map(|(title, results)| (title.to_string(), results))
        .collect()
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

// --- NumberedSeasonTest ---

fn devil_may_cry() -> MediaSearchResult {
    show_result("Devil May Cry", Some("2025"), "235930")
}

fn record_of_ragnarok() -> MediaSearchResult {
    show_result_with(
        "Record of Ragnarok",
        Some("2021"),
        "114868",
        ShowExtras {
            alternative_titles: &["Shuumatsu no Walkure"],
            ..ShowExtras::default()
        },
    )
}

/// The show, season and episode a file was filed as.
fn place_of(run: &ProcessorRun, file_name: &str) -> Option<(Option<String>, i32, i32)> {
    run.episode_of(file_name)
        .map(|episode| (episode.show.tmdb_id, episode.season, episode.episode))
}

fn devil_may_cry_tmdb() -> FakeTmdb {
    FakeTmdb {
        results_by_title: by_title(vec![("devil may cry", vec![devil_may_cry()])]),
        ..FakeTmdb::default()
    }
    .with_seasons("235930", vec![(1, 1..=8), (2, 1..=8)])
}

#[test]
fn a_number_closing_the_title_is_the_season_when_the_show_without_it_has_that_season() {
    let fake = Rc::new(devil_may_cry_tmdb());

    let run = run(
        &fake,
        &[
            "Devil_May_Cry_2_[01]_[HEVC].mkv",
            "Devil_May_Cry_2_[08]_[HEVC].mkv",
        ],
        Options::default(),
    );

    assert_eq!(
        Some((Some("235930".to_string()), 2, 1)),
        place_of(&run, "Devil_May_Cry_2_[01]_[HEVC].mkv")
    );
    assert_eq!(
        Some((Some("235930".to_string()), 2, 8)),
        place_of(&run, "Devil_May_Cry_2_[08]_[HEVC].mkv")
    );
    // Decided once for the show: the second file searches nothing new. The show lookup's search for "devil may cry"
    // is the check's own, so it comes from the cache.
    assert_eq!(
        strings(&["devil may cry", "devil may cry 2"]),
        fake.calls().searched_titles
    );
}

#[test]
fn a_roman_numeral_is_the_season_even_when_the_whole_title_matches_the_same_show() {
    let fake = Rc::new(
        FakeTmdb::new(vec![record_of_ragnarok()])
            .with_seasons("114868", vec![(1, 1..=12), (2, 1..=15), (3, 1..=15)]),
    );

    let run = run(
        &fake,
        &[
            "Shuumatsu_no_Walkure_III_[01]_[HEVC].mkv",
            "Shuumatsu_no_Walkure_III_[13]_[HEVC].mkv",
        ],
        Options::default(),
    );

    assert_eq!(
        Some((Some("114868".to_string()), 3, 1)),
        place_of(&run, "Shuumatsu_no_Walkure_III_[01]_[HEVC].mkv")
    );
    assert_eq!(
        Some((Some("114868".to_string()), 3, 13)),
        place_of(&run, "Shuumatsu_no_Walkure_III_[13]_[HEVC].mkv")
    );
}

#[test]
fn a_number_the_show_has_no_season_for_is_part_of_the_title() {
    let kaiju = show_result("Kaiju No. 8", Some("2024"), "207468");
    let fake = Rc::new(FakeTmdb::new(vec![kaiju]).with_seasons("207468", vec![(1, 1..=12)]));

    let run = run(&fake, &["Kaiju_No_8_[01]_[1080p].mkv"], Options::default());

    assert_eq!(
        Some((Some("207468".to_string()), 1, 1)),
        place_of(&run, "Kaiju_No_8_[01]_[1080p].mkv")
    );
}

#[test]
fn a_number_is_part_of_the_title_when_the_whole_title_is_another_show() {
    let lupin = show_result("Lupin", Some("2021"), "96677");
    let lupin_the_third = show_result_with(
        "Lupin the 3rd",
        Some("1971"),
        "31572",
        ShowExtras {
            alternative_titles: &["Lupin III"],
            ..ShowExtras::default()
        },
    );
    let fake = Rc::new(
        FakeTmdb {
            results_by_title: by_title(vec![
                ("lupin", vec![lupin]),
                ("lupin iii", vec![lupin_the_third]),
            ]),
            ..FakeTmdb::default()
        }
        .with_seasons("96677", vec![(1, 1..=5), (3, 1..=7)])
        .with_seasons("31572", vec![(1, 1..=23)]),
    );

    let run = run(&fake, &["Lupin_III_[01]_[720p].mkv"], Options::default());

    assert_eq!(
        Some((Some("31572".to_string()), 1, 1)),
        place_of(&run, "Lupin_III_[01]_[720p].mkv")
    );
}

#[test]
fn a_season_set_on_the_command_line_agrees_with_the_number_while_one_that_differs_keeps_it_in_the_title()
 {
    let agrees = run(
        &Rc::new(devil_may_cry_tmdb()),
        &["Devil_May_Cry_2_[03]_[HEVC].mkv"],
        with_season(2),
    );
    let differs = run(
        &Rc::new(devil_may_cry_tmdb()),
        &["Devil_May_Cry_2_[03]_[HEVC].mkv"],
        with_season(1),
    );

    assert_eq!(
        Some((Some("235930".to_string()), 2, 3)),
        place_of(&agrees, "Devil_May_Cry_2_[03]_[HEVC].mkv")
    );
    assert_eq!(None, place_of(&differs, "Devil_May_Cry_2_[03]_[HEVC].mkv"));
    assert_eq!(1, differs.stats.skipped());
}

// --- SeasonFromTitleTest ---

// Demon Slayer as TMDB has it: one show, each arc its own season, the arcs' romaji titles among the alternative
// titles tagged with their season.
fn demon_slayer_show() -> MediaSearchResult {
    show_result_with(
        "Demon Slayer: Kimetsu no Yaiba",
        Some("2019"),
        "85937",
        ShowExtras {
            original_title: Some("鬼滅の刃"),
            alternative_titles: &[
                "Kimetsu no Yaiba",
                "Kimetsu no Yaiba: Mugen Ressha-hen",
                "Kimetsu no Yaiba: Yuukaku-hen",
                "Kimetsu no Yaiba: Hashira Geiko-hen",
            ],
            season_titles: &[
                ("Kimetsu no Yaiba: Mugen Ressha-hen", 2),
                ("Kimetsu no Yaiba: Yuukaku-hen", 3),
                ("Kimetsu no Yaiba: Hashira Geiko-hen", 5),
            ],
            ..ShowExtras::default()
        },
    )
}

fn demon_slayer_tmdb() -> Rc<FakeTmdb> {
    Rc::new(FakeTmdb::new(vec![demon_slayer_show()]).with_seasons(
        "85937",
        vec![(1, 1..=26), (2, 1..=7), (3, 1..=11), (5, 1..=8)],
    ))
}

/// The season and episode a file was filed as.
fn season_place_of(run: &ProcessorRun, file_name: &str) -> Option<(i32, i32)> {
    run.episode_of(file_name)
        .map(|episode| (episode.season, episode.episode))
}

#[test]
fn an_arc_release_without_season_numbers_goes_to_the_season_its_title_names() {
    let run = run(
        &demon_slayer_tmdb(),
        &[
            "Kimetsu_no_Yaiba_-_Hashira_Geiko-hen_[01]_[AniLibria]_[WEBRip_1080p_HEVC].mkv",
            "Kimetsu_no_Yaiba_-_Hashira_Geiko-hen_[08]_[AniLibria]_[WEBRip_1080p_HEVC].mkv",
            "Kimetsu_no_Yaiba_-_Yuukaku-hen_[01]_[AniLibria_TV]_[WEBRip_1080p_HEVC].mkv",
            "Kimetsu_no_Yaiba_Mugen_Ressha-hen_(TV)_[07]_[AniLibria_TV]_[WEBRip_1080p_HEVC].mkv",
        ],
        Options::default(),
    );

    assert_eq!(
        Some((5, 1)),
        season_place_of(
            &run,
            "Kimetsu_no_Yaiba_-_Hashira_Geiko-hen_[01]_[AniLibria]_[WEBRip_1080p_HEVC].mkv"
        )
    );
    assert_eq!(
        Some((5, 8)),
        season_place_of(
            &run,
            "Kimetsu_no_Yaiba_-_Hashira_Geiko-hen_[08]_[AniLibria]_[WEBRip_1080p_HEVC].mkv"
        )
    );
    assert_eq!(
        Some((3, 1)),
        season_place_of(
            &run,
            "Kimetsu_no_Yaiba_-_Yuukaku-hen_[01]_[AniLibria_TV]_[WEBRip_1080p_HEVC].mkv"
        )
    );
    assert_eq!(
        Some((2, 7)),
        season_place_of(
            &run,
            "Kimetsu_no_Yaiba_Mugen_Ressha-hen_(TV)_[07]_[AniLibria_TV]_[WEBRip_1080p_HEVC].mkv"
        )
    );
}

// The "s" closing "Eps" is not a season: a folder season of 1 would stop the title lookup.
#[test]
fn an_episode_range_in_the_folder_name_leaves_the_season_to_the_title() {
    let run = run(
        &demon_slayer_tmdb(),
        &["Kimetsu_no_Yaiba_-_Yuukaku-hen_[01]_[AniLibria_TV]_[WEBRip_1080p_HEVC].mkv"],
        Options {
            dir_name: Some("Kimetsu no Yaiba - Yuukaku-hen (Eps 1-11)".to_string()),
            ..Options::default()
        },
    );

    assert_eq!(
        Some((3, 1)),
        season_place_of(
            &run,
            "Kimetsu_no_Yaiba_-_Yuukaku-hen_[01]_[AniLibria_TV]_[WEBRip_1080p_HEVC].mkv"
        )
    );
}

#[test]
fn a_release_named_after_the_whole_show_stays_in_season_1() {
    let run = run(
        &demon_slayer_tmdb(),
        &["Kimetsu_no_Yaiba_[01]_[AniLibria.TV]_[HDTVRip_1080p_HEVC].mkv"],
        Options::default(),
    );

    assert_eq!(
        Some((1, 1)),
        season_place_of(
            &run,
            "Kimetsu_no_Yaiba_[01]_[AniLibria.TV]_[HDTVRip_1080p_HEVC].mkv"
        )
    );
}

#[test]
fn an_arc_release_whose_season_title_the_provider_lacks_is_skipped_instead_of_going_to_season_1() {
    // TMDB without the arcs' season-tagged titles: nothing says which season Yuukaku-hen is.
    let untagged = show_result_with(
        "Demon Slayer: Kimetsu no Yaiba",
        Some("2019"),
        "85937",
        ShowExtras {
            original_title: Some("鬼滅の刃"),
            alternative_titles: &["Kimetsu no Yaiba", "Demon Slayer"],
            ..ShowExtras::default()
        },
    );
    let fake = Rc::new(
        FakeTmdb::new(vec![untagged]).with_seasons("85937", vec![(1, 1..=26), (3, 1..=11)]),
    );

    let run = run(
        &fake,
        &[
            "Kimetsu_no_Yaiba_-_Yuukaku-hen_[10]_[AniLibria_TV]_[WEBRip_1080p_HEVC].mkv",
            "Demon_Slayer_-_Entertainment_District_Arc_[03]_[1080p].mkv",
        ],
        Options::default(),
    );

    assert!(run.recorded.borrow().organized.is_empty());
    assert_eq!(2, run.stats.skipped());
    assert_eq!(Vec::<String>::new(), fake.calls().season_fetches);
}

#[test]
fn a_show_whose_own_title_ends_like_an_arc_is_not_an_arc() {
    let noahs_arc = show_result("Noah's Arc", Some("2005"), "2");

    let run = run(
        &Rc::new(FakeTmdb::new(vec![noahs_arc]).with_seasons("2", vec![(1, 1..=9)])),
        &["Noahs_Arc_[01]_[720p].mkv"],
        Options::default(),
    );

    assert_eq!(
        Some((1, 1)),
        season_place_of(&run, "Noahs_Arc_[01]_[720p].mkv")
    );
}

#[test]
fn a_season_from_the_filename_or_the_command_line_wins_over_the_title() {
    let from_filename = run(
        &demon_slayer_tmdb(),
        &["Kimetsu no Yaiba - Hashira Geiko-hen - S01E03.mkv"],
        Options::default(),
    );
    let from_override = run(
        &demon_slayer_tmdb(),
        &["Kimetsu_no_Yaiba_-_Hashira_Geiko-hen_[03]_[AniLibria]_[WEBRip_1080p_HEVC].mkv"],
        with_season(1),
    );

    assert_eq!(
        Some((1, 3)),
        season_place_of(
            &from_filename,
            "Kimetsu no Yaiba - Hashira Geiko-hen - S01E03.mkv"
        )
    );
    assert_eq!(
        Some((1, 3)),
        season_place_of(
            &from_override,
            "Kimetsu_no_Yaiba_-_Hashira_Geiko-hen_[03]_[AniLibria]_[WEBRip_1080p_HEVC].mkv"
        )
    );
}

// --- ShowYearSearchTest ---

// A bare year closing a scene show name is the show's year ("Doctor.Who.2005.S01E01"), or part of its title
// ("Space.1999.S01E01").

fn year_search_tmdb(fake: FakeTmdb) -> Rc<FakeTmdb> {
    Rc::new(
        fake.with_seasons("57243", vec![(1, 1..=13)])
            .with_seasons("121", vec![(1, 1..=42)])
            .with_seasons("1", vec![(1, 1..=24)]),
    )
}

#[test]
fn a_bare_year_picks_the_show_from_that_year() {
    let fake = year_search_tmdb(FakeTmdb::new(vec![
        show_result("Doctor Who", Some("1963"), "121"),
        show_result("Doctor Who", Some("2005"), "57243"),
    ]));

    let run = run(
        &fake,
        &["Doctor.Who.2005.S01E01.Rose.1080p.mkv"],
        Options::default(),
    );

    assert_eq!(
        Some("57243".to_string()),
        run.show_of("Doctor.Who.2005.S01E01.Rose.1080p.mkv")
    );
    assert_eq!(strings(&["doctor who"]), fake.calls().searched_titles);
}

#[test]
fn a_bare_year_that_belongs_to_the_title_is_matched_as_part_of_it() {
    let fake = year_search_tmdb(FakeTmdb {
        results_by_title: by_title(vec![
            ("space", vec![show_result("Space: 1999", Some("1975"), "1")]),
            (
                "space 1999",
                vec![show_result("Space: 1999", Some("1975"), "1")],
            ),
        ]),
        ..FakeTmdb::default()
    });

    let run = run(
        &fake,
        &[
            "Space.1999.S01E01.Breakaway.mkv",
            "Space.1999.S01E02.Matter.of.Life.and.Death.mkv",
        ],
        Options::default(),
    );

    assert_eq!(
        Some("1".to_string()),
        run.show_of("Space.1999.S01E01.Breakaway.mkv")
    );
    assert_eq!(
        Some("1".to_string()),
        run.show_of("Space.1999.S01E02.Matter.of.Life.and.Death.mkv")
    );
    // Once per show: the second file reuses the cached match
    assert_eq!(
        strings(&["space", "space 1999"]),
        fake.calls().searched_titles
    );
}

#[test]
fn a_show_whose_title_lacks_the_year_is_not_matched_by_the_title_reading() {
    let fake = year_search_tmdb(FakeTmdb {
        results_by_title: by_title(vec![(
            "space 1999",
            vec![show_result("Space", Some("2001"), "1")],
        )]),
        ..FakeTmdb::default()
    });

    let run = run(
        &fake,
        &["Space.1999.S01E01.Breakaway.mkv"],
        Options::default(),
    );

    assert_eq!(None, run.show_of("Space.1999.S01E01.Breakaway.mkv"));
    assert_eq!(1, run.stats.skipped());
}

#[test]
fn a_year_after_the_episode_marker_is_never_read_as_part_of_the_title() {
    let fake = Rc::new(
        FakeTmdb::new(vec![show_result("The Boys", Some("2019"), "1")])
            .with_seasons("1", vec![(3, 1..=8)]),
    );

    let run = run(
        &fake,
        &["The.Boys.S03E01.2022.720p.mkv"],
        Options::default(),
    );

    assert_eq!(
        Some("1".to_string()),
        run.show_of("The.Boys.S03E01.2022.720p.mkv")
    );
    assert_eq!(strings(&["the boys"]), fake.calls().searched_titles);
}

#[test]
fn a_year_set_by_the_user_is_never_read_as_part_of_the_show_title() {
    let fake = year_search_tmdb(FakeTmdb {
        results_by_title: by_title(vec![(
            "space 1999",
            vec![show_result("Space: 1999", Some("1975"), "1")],
        )]),
        ..FakeTmdb::default()
    });

    run(
        &fake,
        &["Space.1999.S01E01.Breakaway.mkv"],
        with_year("1999"),
    );

    assert_eq!(strings(&["space"]), fake.calls().searched_titles);
}

// --- MovieYearSearchTest ---

// TMDB results as seen live (October 2026): the first page of "dracula" or "pinocchio" lacks the 1974 and 2012
// films, which only the search with the year returns.

fn dracula() -> Vec<MediaSearchResult> {
    vec![
        movie_result("Dracula", Some("1931"), "138"),
        movie_result("Dracula", Some("2025"), "1246049"),
    ]
}

fn dracula_1974() -> Vec<MediaSearchResult> {
    vec![
        movie_result_with("Countess Dracula", Some("1971"), "39043", 50.0, &[]),
        movie_result("Dracula", Some("1974"), "86889"),
    ]
}

fn by_year(pairs: Vec<(&str, Vec<MediaSearchResult>)>) -> Vec<(String, Vec<MediaSearchResult>)> {
    by_title(pairs)
}

fn timed_out() -> MetadataError {
    MetadataError::new(ErrorKind::Timeout, "TMDB request timed out searching")
}

#[test]
fn a_film_missing_from_the_first_results_is_found_by_searching_with_the_year() {
    let fake = Rc::new(FakeTmdb {
        movies_by_year: by_year(vec![("1974", dracula_1974())]),
        ..FakeTmdb::new(dracula())
    });

    let run = run(
        &fake,
        &["Dracula.1974.1080p.BluRay.mkv"],
        Options::default(),
    );

    assert_eq!(
        Some("86889".to_string()),
        run.movie_of("Dracula.1974.1080p.BluRay.mkv")
    );
    assert_eq!(strings(&["1974"]), fake.calls().year_searches);
}

#[test]
fn the_film_from_the_filename_year_beats_one_a_year_off() {
    let fake = Rc::new(FakeTmdb {
        movies_by_year: by_year(vec![(
            "2012",
            vec![
                movie_result("Pinocchio", Some("1940"), "10895"),
                movie_result("Pinocchio", Some("2012"), "136619"),
            ],
        )]),
        ..FakeTmdb::new(vec![movie_result("Pinocchio", Some("2013"), "246790")])
    });

    let run = run(
        &fake,
        &["Pinocchio.2012.1080p.BluRay.mkv"],
        Options::default(),
    );

    assert_eq!(
        Some("136619".to_string()),
        run.movie_of("Pinocchio.2012.1080p.BluRay.mkv")
    );
}

// --- A number leading a name: a movie's place in a collection, or an episode ---

#[test]
fn a_numbered_movie_is_filed_when_no_show_fits_its_name_as_well() {
    let supremacy = "[02] The Bourne Supremacy (2004).mkv";
    let sorcerers_stone = "[01] Harry Potter and the Sorcerer's Stone (2001).mkv";
    let fake = Rc::new(FakeTmdb {
        results_by_title: by_title(vec![
            (
                "the bourne supremacy",
                vec![
                    movie_result("The Bourne Supremacy", Some("2004"), "2502"),
                    show_result("The Bourne Supremacy", Some("1988"), "1"),
                ],
            ),
            (
                "harry potter and the sorcerer's stone",
                vec![movie_result(
                    "Harry Potter and the Philosopher's Stone",
                    Some("2001"),
                    "671",
                )],
            ),
        ]),
        ..FakeTmdb::default()
    });

    let run = run(&fake, &[supremacy, sorcerers_stone], Options::default());

    assert_eq!(run.movie_of(supremacy).as_deref(), Some("2502"));
    assert_eq!(run.movie_of(sorcerers_stone).as_deref(), Some("671"));
    assert_eq!(
        fake.calls().searched_titles.len(),
        2,
        "the shows come from the search already made"
    );
}

#[test]
fn a_numbered_name_that_may_be_a_shows_is_skipped() {
    let names = [
        // The show fits better
        "[12] Overlord (2015).mkv",
        // ... as does one from that year, next to a movie from the year before
        "[05] Monster (2004).mkv",
        // ... or as well
        "[01] Death Note (2006).mkv",
        // The year is a later season's: the show's title is closer than the movie's, though another show scores better
        "[05] The Boys (2020).mkv",
        // ... or as close, next to a movie from another year
        "[05] Vikings (2016).mkv",
        // Only a show is found
        "[01] Dark (2017).mkv",
        // No show is found, but the movie is only alike, or has no year
        "[07] Chernobyl (2019).mkv",
        "[08] Westworld (2016).mkv",
    ];
    let fake = Rc::new(FakeTmdb {
        results_by_title: by_title(vec![
            (
                "overlord",
                vec![
                    movie_result("Overlords", Some("2015"), "240483"),
                    show_result("Overlord", Some("2015"), "64196"),
                ],
            ),
            (
                "monster",
                vec![
                    movie_result("Monster", Some("2003"), "504"),
                    show_result("Monster", Some("2004"), "30981"),
                ],
            ),
            (
                "death note",
                vec![
                    movie_result("Death Note", Some("2006"), "16007"),
                    show_result("Death Note", Some("2006"), "13916"),
                ],
            ),
            (
                "the boys",
                vec![
                    movie_result("For the Boys", Some("2020"), "1"),
                    show_result("Four Boys", Some("2020"), "3"),
                    show_result("The Boys", Some("2010"), "76479"),
                ],
            ),
            (
                "vikings",
                vec![
                    movie_result("Vikings", Some("2015"), "2"),
                    show_result("Vikings", Some("2013"), "44217"),
                ],
            ),
            ("dark", vec![show_result("Dark", Some("2017"), "70523")]),
            (
                "chernobyl",
                vec![movie_result("Ice of Chernobyl", Some("2019"), "1540193")],
            ),
            (
                "westworld",
                vec![movie_result("Westworld", None, "1692744")],
            ),
        ]),
        ..FakeTmdb::default()
    });

    let run = run(&fake, &names, Options::default());

    for name in names {
        assert_eq!(run.movie_of(name), None, "{name}");
    }
    assert_eq!(run.stats.skipped(), 8);
    let hint =
        "; its number may be an episode's (use -t for a show, or remove the number for a movie)";
    for reason in [
        "✗ [12] Overlord (2015).mkv — no confident match for 'overlord'",
        "✗ [01] Dark (2017).mkv — no metadata found for 'dark'",
    ] {
        let line = format!("  {reason}{hint}");
        assert!(run.output.contains(&line), "{line}\n{:?}", run.output);
    }
}

#[test]
fn a_numbered_name_with_an_id_is_a_movies_only_when_the_id_is() {
    let movies = "[02] The Bourne Supremacy (2004) [tmdbid-2502].mkv";
    let shows = "[02] The Bourne Supremacy (2004) [tmdbid-76479].mkv";
    let fake = Rc::new(FakeTmdb::new(vec![movie_result(
        "The Bourne Supremacy",
        Some("2004"),
        "2502",
    )]));

    let run = run(&fake, &[movies, shows], Options::default());

    assert_eq!(run.movie_of(movies).as_deref(), Some("2502"));
    assert_eq!(run.movie_of(shows), None);
}

#[test]
fn a_numbered_name_is_an_episodes_when_the_title_of_the_show_is_given() {
    let fake = Rc::new(
        FakeTmdb::new(vec![
            movie_result("Overlord", Some("2015"), "240483"),
            show_result("Overlord", Some("2015"), "64196"),
        ])
        .with_seasons("64196", vec![(1, 1..=13)]),
    );
    let name = "[12] Overlord (2015).mkv";
    let options = Options {
        overrides: Overrides {
            title: Some("Overlord".to_string()),
            ..Overrides::default()
        },
        ..Options::default()
    };

    assert_eq!(
        place_of(&run(&fake, &[name], options), name),
        Some((Some("64196".to_string()), 1, 12))
    );
}

#[test]
fn no_second_search_when_the_first_results_have_the_film_from_that_year() {
    let fake = Rc::new(FakeTmdb::new(vec![
        movie_result("Hamlet", Some("1996"), "10549"),
        movie_result("Hamlet", Some("1990"), "10264"),
    ]));

    let run = run(&fake, &["Hamlet.1990.1080p.mkv"], Options::default());

    assert_eq!(
        Some("10264".to_string()),
        run.movie_of("Hamlet.1990.1080p.mkv")
    );
    assert_eq!(Vec::<String>::new(), fake.calls().year_searches);
}

#[test]
fn no_second_search_without_a_year() {
    let fake = Rc::new(FakeTmdb::new(vec![movie_result(
        "Hamlet",
        Some("1996"),
        "10549",
    )]));

    let run = run(&fake, &["Hamlet.1080p.mkv"], Options::default());

    assert_eq!(Some("10549".to_string()), run.movie_of("Hamlet.1080p.mkv"));
    assert_eq!(Vec::<String>::new(), fake.calls().year_searches);
}

#[test]
fn a_film_of_the_same_title_from_another_year_is_skipped_when_no_search_finds_that_year() {
    let fake = Rc::new(FakeTmdb::new(vec![movie_result(
        "Blade Runner",
        Some("1982"),
        "78",
    )]));

    let run = run(&fake, &["Blade.Runner.1980.1080p.mkv"], Options::default());

    // Searched as "blade runner 1980" too, where the 1982 film has no year to contradict, but its title doesn't have
    // the year.
    assert_eq!(
        strings(&["blade runner", "blade runner 1980"]),
        fake.calls().searched_titles
    );
    assert_eq!(None, run.movie_of("Blade.Runner.1980.1080p.mkv"));
    assert_eq!(1, run.stats.skipped());
}

#[test]
fn a_failed_year_search_keeps_the_match_from_the_first_results() {
    let fake = Rc::new(FakeTmdb {
        year_search_failure: Some(timed_out()),
        ..FakeTmdb::new(vec![movie_result("Pinocchio", Some("2013"), "246790")])
    });

    let run = run(
        &fake,
        &["Pinocchio.2012.1080p.BluRay.mkv"],
        Options::default(),
    );

    assert_eq!(
        Some("246790".to_string()),
        run.movie_of("Pinocchio.2012.1080p.BluRay.mkv")
    );
    assert_eq!(0, run.stats.failed());
}

#[test]
fn a_failed_year_search_with_no_other_candidate_counts_as_failed() {
    let fake = Rc::new(FakeTmdb {
        year_search_failure: Some(timed_out()),
        ..FakeTmdb::new(dracula())
    });

    let run = run(
        &fake,
        &["Dracula.1974.1080p.BluRay.mkv"],
        Options::default(),
    );

    assert_eq!(None, run.movie_of("Dracula.1974.1080p.BluRay.mkv"));
    assert_eq!(1, run.stats.failed());
}

// "kimi no na wa" as TMDB answered it live (October 2026): the first search looks up the aliases of three results,
// not Your Name. (2016), so the year-less "Your Name" wins by its alias. The search with the year looks them up.
fn your_name_undated() -> MediaSearchResult {
    movie_result_with("Your Name", None, "553301", 100.0, &["Kimi no Na wa"])
}

fn kimi_no_na_wa() -> Vec<MediaSearchResult> {
    vec![
        your_name_undated(),
        movie_result_with("Your Name.", Some("2016"), "372058", 20.0, &[]),
    ]
}

fn kimi_no_na_wa_2016() -> Vec<MediaSearchResult> {
    vec![movie_result_with(
        "Your Name.",
        Some("2016"),
        "372058",
        100.0,
        &["Kimi no Na wa."],
    )]
}

#[test]
fn the_aliases_the_year_search_looked_up_are_kept_for_a_film_both_searches_found() {
    let fake = Rc::new(FakeTmdb {
        movies_by_year: by_year(vec![("2016", kimi_no_na_wa_2016())]),
        ..FakeTmdb::new(kimi_no_na_wa())
    });

    let run = run(&fake, &["Kimi.no.Na.wa.2016.1080p.mkv"], Options::default());

    assert_eq!(
        Some("372058".to_string()),
        run.movie_of("Kimi.no.Na.wa.2016.1080p.mkv")
    );
    assert_eq!(strings(&["2016"]), fake.calls().year_searches);
}

#[test]
fn the_copy_with_aliases_is_kept_over_one_of_the_same_confidence() {
    // The aliases decide, not the confidence: equal here, it would keep the first search's copy.
    let fake = Rc::new(FakeTmdb {
        movies_by_year: by_year(vec![(
            "2016",
            vec![movie_result_with(
                "Your Name.",
                Some("2016"),
                "372058",
                20.0,
                &["Kimi no Na wa."],
            )],
        )]),
        ..FakeTmdb::new(vec![
            your_name_undated(),
            movie_result_with("Your Name.", Some("2016"), "372058", 20.0, &[]),
        ])
    });

    let run = run(&fake, &["Kimi.no.Na.wa.2016.1080p.mkv"], Options::default());

    assert_eq!(
        Some("372058".to_string()),
        run.movie_of("Kimi.no.Na.wa.2016.1080p.mkv")
    );
}

#[test]
fn the_aliases_the_first_search_looked_up_are_kept_when_the_year_search_has_none() {
    // An undated film from the first search, with its aliases, against the year search's copy without them.
    let fake = Rc::new(FakeTmdb {
        movies_by_year: by_year(vec![(
            "2016",
            vec![movie_result_with("Your Name.", None, "372058", 20.0, &[])],
        )]),
        ..FakeTmdb::new(vec![movie_result_with(
            "Your Name.",
            None,
            "372058",
            100.0,
            &["Kimi no Na wa."],
        )])
    });

    let run = run(&fake, &["Kimi.no.Na.wa.2016.1080p.mkv"], Options::default());

    assert_eq!(
        Some("372058".to_string()),
        run.movie_of("Kimi.no.Na.wa.2016.1080p.mkv")
    );
    assert_eq!(strings(&["2016"]), fake.calls().year_searches);
}

// "Wonder.Woman.1984.1080p": the 1984 is the title's, and no Wonder Woman film is from 1984. The year-less
// "WONDER WOMAN 1944" resembles "wonder woman" enough to pass on its own.
fn wonder_woman() -> Vec<MediaSearchResult> {
    vec![
        movie_result("Wonder Woman", Some("2017"), "297762"),
        movie_result("Wonder Woman", Some("1974"), "161620"),
        movie_result_with("WONDER WOMAN 1944", None, "1782318", 73.3, &[]),
    ]
}

fn wonder_woman_1984() -> Vec<MediaSearchResult> {
    vec![movie_result("Wonder Woman 1984", Some("2020"), "464052")]
}

#[test]
fn a_year_that_belongs_to_the_title_is_matched_as_part_of_it() {
    let fake = Rc::new(FakeTmdb {
        results_by_title: by_title(vec![("wonder woman 1984", wonder_woman_1984())]),
        ..FakeTmdb::new(wonder_woman())
    });

    let run = run(&fake, &["Wonder.Woman.1984.1080p.mkv"], Options::default());

    assert_eq!(
        Some("464052".to_string()),
        run.movie_of("Wonder.Woman.1984.1080p.mkv")
    );
    assert_eq!(
        strings(&["wonder woman", "wonder woman 1984"]),
        fake.calls().searched_titles
    );
}

#[test]
fn the_title_is_not_searched_with_the_year_when_a_film_from_that_year_matches() {
    let fake = Rc::new(FakeTmdb {
        results_by_title: by_title(vec![(
            "alien 1979",
            vec![movie_result("Alien 1979", Some("2020"), "1")],
        )]),
        ..FakeTmdb::new(vec![movie_result("Alien", Some("1979"), "348")])
    });

    let run = run(&fake, &["Alien.1979.1080p.mkv"], Options::default());

    assert_eq!(
        Some("348".to_string()),
        run.movie_of("Alien.1979.1080p.mkv")
    );
    assert_eq!(strings(&["alien"]), fake.calls().searched_titles);
}

#[test]
fn the_title_reading_does_not_replace_a_better_match() {
    // Pinocchio (2013) is a year off but matches far better than an unrelated "Pinocchio 2012".
    let fake = Rc::new(FakeTmdb {
        results_by_title: by_title(vec![(
            "pinocchio 2012",
            vec![movie_result_with(
                "Pinocchio 2012 Behind the Scenes",
                Some("2013"),
                "2",
                50.0,
                &[],
            )],
        )]),
        ..FakeTmdb::new(vec![movie_result("Pinocchio", Some("2013"), "246790")])
    });

    let run = run(
        &fake,
        &["Pinocchio.2012.1080p.BluRay.mkv"],
        Options::default(),
    );

    assert_eq!(
        Some("246790".to_string()),
        run.movie_of("Pinocchio.2012.1080p.BluRay.mkv")
    );
}

// Kotlin names it as the show test does; the suffix keeps the two Rust names apart in one file.
#[test]
fn a_year_set_by_the_user_is_never_read_as_part_of_the_movie_title() {
    let fake = Rc::new(FakeTmdb {
        results_by_title: by_title(vec![("wonder woman 1984", wonder_woman_1984())]),
        ..FakeTmdb::new(wonder_woman())
    });

    run(&fake, &["Wonder.Woman.1984.1080p.mkv"], with_year("1984"));

    assert_eq!(strings(&["wonder woman"]), fake.calls().searched_titles);
}

// --- MetadataRepositoryCacheTest ---

// What the repository keeps for the run, through the real provider: what TMDB answered is asked once, a failed
// request is asked again, and a cached answer is the one the request would give.

type Answer = Result<HttpResponse, TransportError>;

/// Answers TMDB's requests in its place (Kotlin: `MockEngine`), and notes each as its path with the query and year.
struct MockTransport {
    requests: Rc<RefCell<Vec<String>>>,
    handler: Box<dyn Fn(&HttpRequest) -> Answer>,
}

impl Transport for MockTransport {
    fn get(&self, request: &HttpRequest) -> Answer {
        let mut noted = path_of(request);
        if let Some(query) = parameter(request, "query") {
            noted.push_str(&format!("?{query}"));
        }
        if let Some(year) = parameter(request, "year") {
            noted.push_str(&format!("&{year}"));
        }
        self.requests.borrow_mut().push(noted);
        (self.handler)(request)
    }
}

/// The request's path as Ktor's `encodedPath` gives it: "/3/search/multi".
fn path_of(request: &HttpRequest) -> String {
    format!("/3/{}", request.encoded_path())
}

fn parameter<'a>(request: &'a HttpRequest, name: &str) -> Option<&'a str> {
    request
        .query
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// TMDB's body for an ID or path it doesn't know, sent with HTTP 404.
const TMDB_NOT_FOUND: &str = r#"{"success":false,"status_code":34,"status_message":"The resource you requested could not be found."}"#;

fn respond_json(body: &str, status: u16) -> Answer {
    Ok(HttpResponse {
        status,
        headers: vec![("Content-Type".to_string(), "application/json".to_string())],
        body: body.as_bytes().to_vec(),
    })
}

fn ok(body: &str) -> Answer {
    respond_json(body, 200)
}

fn not_found() -> Answer {
    respond_json(TMDB_NOT_FOUND, 404)
}

fn server_error() -> Answer {
    respond_json(r#"{"success":false}"#, 500)
}

fn no_delay() -> TmdbTimeouts {
    TmdbTimeouts {
        retry_delay: Box::new(|_| {}),
        ..TmdbTimeouts::default()
    }
}

/// A repository over the real provider, whose requests [handler] answers; the requests are noted in the list returned.
fn repository(
    template: NamingStrategy,
    timeouts: TmdbTimeouts,
    handler: impl Fn(&HttpRequest) -> Answer + 'static,
) -> (MetadataRepository, Rc<RefCell<Vec<String>>>) {
    let requests = Rc::new(RefCell::new(Vec::new()));
    let credentials = TmdbCredentials {
        api_key: Some("secret-key".to_string()),
        access_token: None,
        source: Source::User,
    };
    let transport = MockTransport {
        requests: Rc::clone(&requests),
        handler: Box::new(handler),
    };
    let provider = TmdbProvider::new(TmdbHttp::new(credentials, timeouts, Box::new(transport)));
    let repository =
        MetadataRepository::new(MetadataService::new(vec![Box::new(provider)], template));
    (repository, requests)
}

fn quiet() -> Log {
    Log::new(false, |_| {})
}

fn noted(requests: &Rc<RefCell<Vec<String>>>) -> Vec<String> {
    requests.borrow().clone()
}

const GHOSTS: &str = r#"{"results": [{"media_type": "tv", "id": 1, "name": "Ghosts", "original_name": "Ghosts", "first_air_date": "2021-10-07"}]}"#;
const GHOSTS_MOVIE: &str = r#"{"results": [{"id": 2, "title": "Ghosts", "original_title": "Ghosts", "release_date": "2021-01-01"}]}"#;

fn single_title(results: Vec<MediaSearchResult>) -> String {
    assert_eq!(1, results.len());
    results[0].common().title.clone()
}

#[test]
fn a_search_is_asked_once_per_exact_query_and_year() {
    let (repository, requests) = repository(NamingStrategy::Jellyfin, no_delay(), |request| {
        if path_of(request) == "/3/search/movie" {
            ok(GHOSTS_MOVIE)
        } else {
            ok(GHOSTS)
        }
    });
    let log = quiet();
    for _ in 0..2 {
        assert_eq!(
            "Ghosts",
            single_title(repository.search(&log, "ghosts", None).unwrap())
        );
    }
    repository.search(&log, "ghosts", Some("2021")).unwrap();
    repository.search(&log, "Ghosts", None).unwrap();
    for _ in 0..2 {
        repository.search_movies(&log, "ghosts", "2021").unwrap();
    }
    repository.search_movies(&log, "ghosts", "2019").unwrap();
    // TMDB's general search ignores the year, but a search is only answered from the cache when it is the same.
    assert_eq!(
        strings(&[
            "/3/search/multi?ghosts",
            "/3/search/multi?ghosts",
            "/3/search/multi?Ghosts",
            "/3/search/movie?ghosts&2021",
            "/3/search/movie?ghosts&2019",
        ]),
        noted(&requests)
    );
}

#[test]
fn a_failed_search_is_asked_again() {
    let failures = Cell::new(1);
    let (repository, requests) = repository(NamingStrategy::Jellyfin, no_delay(), move |_| {
        let left = failures.get();
        failures.set(left - 1);
        if left > 0 { server_error() } else { ok(GHOSTS) }
    });
    let log = quiet();
    assert!(repository.search(&log, "ghosts", None).is_err());
    for _ in 0..2 {
        assert_eq!(
            "Ghosts",
            single_title(repository.search(&log, "ghosts", None).unwrap())
        );
    }
    assert_eq!(
        strings(&["/3/search/multi?ghosts", "/3/search/multi?ghosts"]),
        noted(&requests)
    );
}

// "Demon Slayer" resembles none of the arcs' queries, so each search looks its aliases up; a 404 for the film.
fn demon_slayer() -> MediaSearchResult {
    MediaSearchResult::TvShow(
        SearchResult {
            title: "Demon Slayer: Kimetsu no Yaiba".to_string(),
            year: Some("2019".to_string()),
            tmdb_id: Some("85937".to_string()),
            provider: "TMDb".to_string(),
            ..SearchResult::default()
        },
        SeasonTitles::default(),
    )
}

const MUGEN_TRAIN_TITLE: &str = "Demon Slayer -Kimetsu no Yaiba- The Movie: Mugen Train";

fn mugen_train() -> MediaSearchResult {
    MediaSearchResult::Movie(SearchResult {
        title: MUGEN_TRAIN_TITLE.to_string(),
        year: Some("2020".to_string()),
        tmdb_id: Some("635302".to_string()),
        provider: "TMDb".to_string(),
        ..SearchResult::default()
    })
}

const ALIASES: &str = r#"{"id": 85937, "results": [
        {"iso_3166_1": "JP", "title": "Kimetsu no Yaiba", "type": "Romaji"},
        {"iso_3166_1": "JP", "title": "Kimetsu no Yaiba: Yuukaku-hen", "type": "Season 3 Romaji"}
    ]}"#;

/// Answers the show's alternative titles (after [failures] failures), and 404 to anything else.
fn alias_handler(failures: i32) -> impl Fn(&HttpRequest) -> Answer {
    let left = Cell::new(failures);
    move |request| match path_of(request).as_str() {
        "/3/tv/85937/alternative_titles" => {
            let now = left.get();
            left.set(now - 1);
            if now > 0 { server_error() } else { ok(ALIASES) }
        }
        _ => not_found(),
    }
}

fn yuukaku_hen() -> SeasonTitles {
    SeasonTitles::from_pairs([("Kimetsu no Yaiba: Yuukaku-hen".to_string(), 3)])
}

/// The best confidence of [result]'s titles for [query], as Kotlin's `maxOf` gives it.
fn best_confidence(result: &MediaSearchResult, query: &str) -> f64 {
    result
        .all_titles()
        .iter()
        .map(|title| calculate_title_confidence(query, title))
        .reduce(f64::max)
        .expect("a title")
}

#[test]
fn a_records_aliases_are_fetched_once_and_a_404_is_kept_as_none() {
    let (repository, requests) = repository(NamingStrategy::Jellyfin, no_delay(), alias_handler(0));
    let log = quiet();
    let results = vec![demon_slayer(), mugen_train()];
    let first = repository
        .with_alternative_titles(&log, results.clone(), "kimetsu no yaiba")
        .unwrap();
    let second = repository
        .with_alternative_titles(&log, results, "kimetsu no yaiba yuukaku-hen")
        .unwrap();
    assert_eq!(
        strings(&[
            "/3/tv/85937/alternative_titles",
            "/3/movie/635302/alternative_titles"
        ]),
        noted(&requests)
    );

    // The cached aliases are what the lookup gave, scored for each search's own query.
    for enriched in [&first, &second] {
        assert_eq!(
            strings(&["Kimetsu no Yaiba", "Kimetsu no Yaiba: Yuukaku-hen"]),
            enriched[0].common().alternative_titles
        );
        assert_eq!(Some(&yuukaku_hen()), enriched[0].season_titles());
        assert_eq!(mugen_train(), enriched[1]);
    }
    assert_eq!(
        best_confidence(&first[0], "kimetsu no yaiba"),
        first[0].common().match_confidence
    );
    assert_eq!(
        best_confidence(&second[0], "kimetsu no yaiba yuukaku-hen"),
        second[0].common().match_confidence
    );
}

#[test]
fn a_failed_alias_lookup_is_fetched_again() {
    let (repository, requests) = repository(NamingStrategy::Jellyfin, no_delay(), alias_handler(1));
    let log = quiet();
    assert!(
        repository
            .with_alternative_titles(&log, vec![demon_slayer()], "kimetsu no yaiba")
            .is_err()
    );
    let enriched = repository
        .with_alternative_titles(&log, vec![demon_slayer()], "kimetsu no yaiba")
        .unwrap();
    assert_eq!(1, enriched.len());
    assert_eq!(2, enriched[0].common().alternative_titles.len());
    assert_eq!(
        strings(&[
            "/3/tv/85937/alternative_titles",
            "/3/tv/85937/alternative_titles"
        ]),
        noted(&requests)
    );
}

#[test]
fn cached_aliases_reach_only_the_results_a_lookup_would() {
    let (repository, requests) = repository(NamingStrategy::Jellyfin, no_delay(), alias_handler(0));
    let log = quiet();
    let named = match demon_slayer() {
        MediaSearchResult::TvShow(result, titles) => MediaSearchResult::TvShow(
            SearchResult {
                match_confidence: 100.0,
                ..result
            },
            titles,
        ),
        movie => movie,
    };
    repository
        .with_alternative_titles(&log, vec![demon_slayer()], "kimetsu no yaiba")
        .unwrap();
    // Here the record resembles the query by its own title, so no lookup would give it aliases.
    let enriched = repository
        .with_alternative_titles(&log, vec![named.clone()], "demon slayer kimetsu no yaiba")
        .unwrap();
    assert_eq!(1, enriched.len());
    assert_eq!(named, enriched[0]);
    assert_eq!(
        strings(&["/3/tv/85937/alternative_titles"]),
        noted(&requests)
    );
}

#[test]
fn a_cached_alias_set_counts_toward_the_lookups_a_search_makes() {
    let (repository, requests) = repository(NamingStrategy::Jellyfin, no_delay(), alias_handler(0));
    let log = quiet();
    let others: Vec<MediaSearchResult> = (1..=3)
        .map(|number| {
            MediaSearchResult::TvShow(
                SearchResult {
                    title: format!("Unrelated {number}"),
                    year: Some("2020".to_string()),
                    tmdb_id: Some(number.to_string()),
                    provider: "TMDb".to_string(),
                    ..SearchResult::default()
                },
                SeasonTitles::default(),
            )
        })
        .collect();
    repository
        .with_alternative_titles(&log, vec![demon_slayer()], "kimetsu no yaiba")
        .unwrap();
    let mut results = vec![demon_slayer()];
    results.extend(others.iter().cloned());
    let enriched = repository
        .with_alternative_titles(&log, results, "kimetsu no yaiba")
        .unwrap();
    // Without the cache, the second search would look up the first three of its results (MAX_ALT_TITLES_LOOKUPS): the
    // cached record is one of them, so it fetches two more, and the fourth result stays as it is.
    assert_eq!(
        strings(&[
            "/3/tv/85937/alternative_titles",
            "/3/tv/1/alternative_titles",
            "/3/tv/2/alternative_titles"
        ]),
        noted(&requests)
    );
    assert_eq!(2, enriched[0].common().alternative_titles.len());
    assert_eq!(others[2], enriched[3]);
}

const INCEPTION: &str = r#"{"id": 27205, "title": "Inception", "original_title": "Inception", "release_date": "2010-07-15", "imdb_id": "tt1375666", "alternative_titles": {"titles": []}}"#;

fn media_id(database: Database, id: &str, from_title: bool) -> MediaId {
    MediaId {
        database,
        id: id.to_string(),
        from_title,
    }
}

fn tmdb_id_of(found: Option<MediaSearchResult>) -> Option<String> {
    found.and_then(|result| result.common().tmdb_id.clone())
}

fn imdb_id_of(found: Option<MediaSearchResult>) -> Option<String> {
    found.and_then(|result| result.common().imdb_id.clone())
}

#[test]
fn a_record_is_looked_up_once_per_id_and_a_missing_one_is_kept() {
    let (repository, requests) = repository(NamingStrategy::Jellyfin, no_delay(), |request| {
        match path_of(request).as_str() {
            "/3/find/tt1375666" => ok(
                r#"{"movie_results": [{"id": 27205, "title": "Inception", "original_title": "Inception"}], "tv_results": []}"#,
            ),
            "/3/movie/27205" => ok(INCEPTION),
            _ => not_found(),
        }
    });
    let log = quiet();
    let imdb = media_id(Database::Imdb, "tt1375666", false);
    for _ in 0..2 {
        assert_eq!(
            Some("27205".to_string()),
            tmdb_id_of(repository.find_movie(&log, &imdb).unwrap())
        );
    }
    // Named by its ID as the title ("imdb-tt1375666"), it is the same record.
    let from_title = MediaId {
        from_title: true,
        ..imdb.clone()
    };
    assert_eq!(
        Some("27205".to_string()),
        tmdb_id_of(repository.find_movie(&log, &from_title).unwrap())
    );
    // A show and a movie are looked up apart.
    assert!(repository.find_show(&log, &imdb).unwrap().is_none());
    for _ in 0..2 {
        assert!(
            repository
                .find_movie(&log, &media_id(Database::Tmdb, "1", false))
                .unwrap()
                .is_none()
        );
    }
    assert_eq!(
        strings(&[
            "/3/find/tt1375666",
            "/3/movie/27205",
            "/3/find/tt1375666",
            "/3/movie/1"
        ]),
        noted(&requests)
    );
}

#[test]
fn a_failed_record_lookup_is_asked_again() {
    let failures = Cell::new(1);
    let (repository, requests) = repository(NamingStrategy::Jellyfin, no_delay(), move |_| {
        let left = failures.get();
        failures.set(left - 1);
        if left > 0 {
            server_error()
        } else {
            ok(INCEPTION)
        }
    });
    let log = quiet();
    let id = media_id(Database::Tmdb, "27205", false);
    assert!(repository.find_movie(&log, &id).is_err());
    for _ in 0..2 {
        let found = repository.find_movie(&log, &id).unwrap();
        assert_eq!(
            Some("Inception".to_string()),
            found.map(|result| result.common().title.clone())
        );
    }
    assert_eq!(
        strings(&["/3/movie/27205", "/3/movie/27205"]),
        noted(&requests)
    );
}

// With the Plex template, which names the IMDb ID, the alias lookup fetches the record's details with the aliases
// appended (and a show's external IDs): what movie() and show() ask for.

/// A JSON string, or null.
fn json_text(value: Option<&str>) -> String {
    value.map_or_else(|| "null".to_string(), |text| format!("\"{text}\""))
}

fn show_details(imdb_id: Option<&str>) -> String {
    format!(
        r#"{{"id": 85937, "name": "Demon Slayer: Kimetsu no Yaiba", "first_air_date": "2019-04-06",
        "external_ids": {{"imdb_id": {}}}, "alternative_titles": {ALIASES}}}"#,
        json_text(imdb_id)
    )
}

fn movie_details(imdb_id: Option<&str>) -> String {
    format!(
        r#"{{"id": 635302, "title": "{MUGEN_TRAIN_TITLE}", "release_date": "2020-10-16",
        "imdb_id": {}, "alternative_titles": {{"titles": [{{"iso_3166_1": "JP", "title": "Mugen Ressha-hen", "type": ""}}]}}}}"#,
        json_text(imdb_id)
    )
}

fn demon_slayer_match() -> CanonicalShow {
    CanonicalShow {
        title: "Demon Slayer: Kimetsu no Yaiba".to_string(),
        year: Some(2019),
        imdb_id: None,
        tmdb_id: Some("85937".to_string()),
    }
}

fn mugen_train_match() -> CanonicalMovie {
    CanonicalMovie {
        title: MUGEN_TRAIN_TITLE.to_string(),
        year: Some(2020),
        imdb_id: None,
        tmdb_id: Some("635302".to_string()),
    }
}

/// Answers the Plex alias lookups with [show] and [movie] (`None`: 404), and `external_ids` with tt + the TMDB ID.
fn plex_handler(show: Option<String>, movie: Option<String>) -> impl Fn(&HttpRequest) -> Answer {
    move |request| {
        let append = parameter(request, "append_to_response");
        match path_of(request).as_str() {
            "/3/tv/85937" => match &show {
                Some(body) if append == Some("alternative_titles,external_ids") => ok(body),
                _ => not_found(),
            },
            "/3/movie/635302" => match &movie {
                Some(body) if append == Some("alternative_titles") => ok(body),
                _ => not_found(),
            },
            "/3/tv/85937/external_ids" => ok(r#"{"id": 85937, "imdb_id": "tt85937"}"#),
            "/3/movie/635302/external_ids" => ok(r#"{"id": 635302, "imdb_id": "tt635302"}"#),
            _ => not_found(),
        }
    }
}

#[test]
fn with_plex_an_alias_lookup_brings_the_imdb_id_along() {
    let (repository, requests) = repository(
        NamingStrategy::Plex,
        no_delay(),
        plex_handler(
            Some(show_details(Some("tt9335498"))),
            Some(movie_details(Some("tt11032374"))),
        ),
    );
    let log = quiet();
    let enriched = repository
        .with_alternative_titles(
            &log,
            vec![demon_slayer(), mugen_train()],
            "kimetsu no yaiba",
        )
        .unwrap();
    assert_eq!(
        strings(&["Kimetsu no Yaiba", "Kimetsu no Yaiba: Yuukaku-hen"]),
        enriched[0].common().alternative_titles
    );
    assert_eq!(Some(&yuukaku_hen()), enriched[0].season_titles());
    assert_eq!(
        strings(&["Mugen Ressha-hen"]),
        enriched[1].common().alternative_titles
    );
    let show = repository
        .show_with_imdb_id(&log, demon_slayer_match())
        .unwrap();
    let movie = repository
        .movie_with_imdb_id(&log, mugen_train_match())
        .unwrap();
    assert_eq!(Some("tt9335498".to_string()), show.imdb_id);
    assert_eq!(Some("tt11032374".to_string()), movie.imdb_id);
    // No external_ids call: the lookups brought the IDs.
    assert_eq!(
        strings(&["/3/tv/85937", "/3/movie/635302"]),
        noted(&requests)
    );
}

#[test]
fn with_plex_a_record_the_alias_lookup_has_no_imdb_id_for_is_kept_without_one() {
    let (repository, requests) = repository(
        NamingStrategy::Plex,
        no_delay(),
        plex_handler(Some(show_details(None)), Some(movie_details(None))),
    );
    let log = quiet();
    repository
        .with_alternative_titles(
            &log,
            vec![demon_slayer(), mugen_train()],
            "kimetsu no yaiba",
        )
        .unwrap();
    let show = repository
        .show_with_imdb_id(&log, demon_slayer_match())
        .unwrap();
    let movie = repository
        .movie_with_imdb_id(&log, mugen_train_match())
        .unwrap();
    // As an external_ids lookup answering null leaves them: TMDB has none.
    assert_eq!(demon_slayer_match(), show);
    assert_eq!(mugen_train_match(), movie);
    assert_eq!(
        strings(&["/3/tv/85937", "/3/movie/635302"]),
        noted(&requests)
    );
}

#[test]
fn with_plex_an_alias_lookup_tmdb_has_no_record_for_leaves_the_imdb_id_to_its_own_lookup() {
    let (repository, requests) =
        repository(NamingStrategy::Plex, no_delay(), plex_handler(None, None));
    let log = quiet();
    repository
        .with_alternative_titles(&log, vec![demon_slayer()], "kimetsu no yaiba")
        .unwrap();
    let show = repository
        .show_with_imdb_id(&log, demon_slayer_match())
        .unwrap();
    assert_eq!(Some("tt85937".to_string()), show.imdb_id);
    assert_eq!(
        strings(&["/3/tv/85937", "/3/tv/85937/external_ids"]),
        noted(&requests)
    );
}

#[test]
fn with_plex_a_failed_alias_lookup_leaves_the_imdb_id_to_its_own_lookup() {
    let failing = Rc::new(Cell::new(true));
    let answers = plex_handler(Some(show_details(Some("tt9335498"))), None);
    let fails = Rc::clone(&failing);
    let (repository, requests) = repository(NamingStrategy::Plex, no_delay(), move |request| {
        if path_of(request) == "/3/tv/85937" && fails.get() {
            server_error()
        } else {
            answers(request)
        }
    });
    let log = quiet();
    // Nothing else resembles the query, so the missing alias may be the match: the search fails.
    assert!(
        repository
            .with_alternative_titles(&log, vec![demon_slayer()], "kimetsu no yaiba")
            .is_err()
    );
    failing.set(false);
    let show = repository
        .show_with_imdb_id(&log, demon_slayer_match())
        .unwrap();
    // The failed lookup kept neither the aliases nor an IMDb ID: the ID is looked up on its own, not taken as none.
    assert_eq!(Some("tt85937".to_string()), show.imdb_id);
    assert_eq!(
        strings(&["/3/tv/85937", "/3/tv/85937/external_ids"]),
        noted(&requests)
    );
}

#[test]
fn with_plex_an_alias_lookup_with_no_answer_leaves_the_imdb_id_to_a_lookup_that_must_succeed() {
    let external_ids_fail = Rc::new(Cell::new(true));
    let answers = plex_handler(Some(show_details(Some("tt9335498"))), None);
    let timeouts = TmdbTimeouts {
        request_millis: 5_000,
        optional_request_millis: 200,
        retries: 0,
        retry_delay: Box::new(|_| {}),
        ..TmdbTimeouts::default()
    };
    let fail = Rc::clone(&external_ids_fail);
    let (repository, requests) = repository(NamingStrategy::Plex, timeouts, move |request| {
        let path = path_of(request);
        if path == "/3/tv/85937" {
            // Kotlin's handler never answers, so the optional lookup times out.
            Err(TransportError::Timeout)
        } else if path.ends_with("/external_ids") && fail.get() {
            respond_json(r#"{"success":false}"#, 503)
        } else {
            answers(request)
        }
    });
    let log = quiet();
    assert!(
        repository
            .with_alternative_titles(&log, vec![demon_slayer()], "kimetsu no yaiba")
            .is_err()
    );
    // The IMDb ID is still required: its own lookup failing fails, rather than naming the show without one.
    assert_eq!(
        Some("HTTP 503 fetching external IDs of 'Demon Slayer: Kimetsu no Yaiba'".to_string()),
        repository
            .show_with_imdb_id(&log, demon_slayer_match())
            .err()
            .map(|error| error.message().to_string())
    );
    external_ids_fail.set(false);
    assert_eq!(
        Some("tt85937".to_string()),
        repository
            .show_with_imdb_id(&log, demon_slayer_match())
            .unwrap()
            .imdb_id
    );
    assert_eq!(
        strings(&[
            "/3/tv/85937",
            "/3/tv/85937/external_ids",
            "/3/tv/85937/external_ids"
        ]),
        noted(&requests)
    );
}

#[test]
fn with_jellyfin_the_alias_lookup_stays_the_alternative_titles_alone() {
    let (repository, requests) = repository(NamingStrategy::Jellyfin, no_delay(), alias_handler(0));
    repository
        .with_alternative_titles(&quiet(), vec![demon_slayer()], "kimetsu no yaiba")
        .unwrap();
    assert_eq!(
        strings(&["/3/tv/85937/alternative_titles"]),
        noted(&requests)
    );
}

#[test]
fn with_plex_a_record_looked_up_by_id_brings_its_imdb_id_along() {
    let (repository, requests) = repository(NamingStrategy::Plex, no_delay(), |request| {
        match path_of(request).as_str() {
            "/3/tv/85937" => ok(&show_details(Some("tt9335498"))),
            _ => not_found(),
        }
    });
    let log = quiet();
    repository
        .find_show(&log, &media_id(Database::Tmdb, "85937", false))
        .unwrap();
    // A search result for the same record, which carries no IMDb ID, takes it from the record.
    let show = repository
        .show_with_imdb_id(&log, demon_slayer_match())
        .unwrap();
    assert_eq!(Some("tt9335498".to_string()), show.imdb_id);
    assert_eq!(strings(&["/3/tv/85937"]), noted(&requests));
}

#[test]
fn with_plex_a_record_looked_up_by_id_without_an_imdb_id_leaves_it_to_its_own_lookup() {
    let show_body = format!(
        r#"{{"id": 85937, "name": "Demon Slayer: Kimetsu no Yaiba", "first_air_date": "2019-04-06", "alternative_titles": {ALIASES}}}"#
    );
    let (repository, requests) = repository(NamingStrategy::Plex, no_delay(), move |request| {
        match path_of(request).as_str() {
            // No external_ids object: the answer says nothing about the IMDb ID.
            "/3/tv/85937" => ok(&show_body),
            "/3/tv/85937/external_ids" => ok(r#"{"id": 85937, "imdb_id": "tt9335498"}"#),
            "/3/movie/1721501" => ok(
                r#"{"id": 1721501, "title": "?", "release_date": "2026-01-01", "imdb_id": null, "alternative_titles": {"titles": []}}"#,
            ),
            "/3/movie/1721501/external_ids" => ok(r#"{"id": 1721501, "imdb_id": null}"#),
            _ => not_found(),
        }
    });
    let log = quiet();
    assert_eq!(
        None,
        imdb_id_of(
            repository
                .find_show(&log, &media_id(Database::Tmdb, "85937", false))
                .unwrap()
        )
    );
    assert_eq!(
        None,
        imdb_id_of(
            repository
                .find_movie(&log, &media_id(Database::Tmdb, "1721501", true))
                .unwrap()
        )
    );
    let show = repository
        .show_with_imdb_id(&log, demon_slayer_match())
        .unwrap();
    let movie = repository
        .movie_with_imdb_id(
            &log,
            CanonicalMovie {
                title: "?".to_string(),
                year: Some(2026),
                imdb_id: None,
                tmdb_id: Some("1721501".to_string()),
            },
        )
        .unwrap();
    // The IMDb ID is looked up on its own, as for a search result: the show's is found, and the movie has none.
    assert_eq!(Some("tt9335498".to_string()), show.imdb_id);
    assert_eq!(None, movie.imdb_id);
    assert_eq!(
        strings(&[
            "/3/tv/85937",
            "/3/movie/1721501",
            "/3/tv/85937/external_ids",
            "/3/movie/1721501/external_ids"
        ]),
        noted(&requests)
    );
}

// --- MetadataRepositoryTest ---

#[test]
fn a_movie_and_a_show_with_one_tmdb_number_look_their_imdb_ids_up_apart() {
    let fake = Rc::new(FakeTmdb::new(Vec::new()));
    let repository = MetadataRepository::new(MetadataService::new(
        vec![Box::new(SharedTmdb(Rc::clone(&fake)))],
        NamingStrategy::Plex,
    ));
    let log = quiet();
    let breaking_bad = CanonicalShow {
        title: "Breaking Bad".to_string(),
        year: Some(2008),
        imdb_id: None,
        tmdb_id: Some("1396".to_string()),
    };
    repository
        .movie_with_imdb_id(
            &log,
            CanonicalMovie {
                title: "Some Film".to_string(),
                year: Some(2008),
                imdb_id: None,
                tmdb_id: Some("1396".to_string()),
            },
        )
        .unwrap();
    repository
        .show_with_imdb_id(&log, breaking_bad.clone())
        .unwrap();
    repository.show_with_imdb_id(&log, breaking_bad).unwrap();
    assert_eq!(strings(&["1396", "1396"]), fake.calls().external_id_lookups);
}
