//! The processor's lookups, ported from the Kotlin tests `IdLookupTest` (the ID a path names picks the match),
//! `EpisodeFallbackTest` (runner-up shows, episode groups and multi-episode files) and `AliasLookupTest` (when a
//! search's alternative titles are looked up, through the real TMDB provider).

mod processor;
mod support;

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use plexify::core::processor::Overrides;
use plexify::data::tmdb::{
    HttpRequest, HttpResponse, Source, TmdbCredentials, TmdbHttp, TmdbProvider, TmdbTimeouts,
    Transport, TransportError,
};
use plexify::data::{ErrorKind, MetadataError};
use plexify::domain::model::{
    CanonicalEpisode, CanonicalShow, EpisodeGroup, EpisodeGroupPart, EpisodeGroupType,
    MediaSearchResult,
};
use plexify::domain::naming::strategy::NamingStrategy;
use plexify::files::organizer::LibraryMedia;
use processor::{
    FakeTmdb, Options, ProcessorRun, SharedTmdb, ShowExtras, movie_result_with, run_processor,
    show_result, show_result_with,
};

/// Runs the processor over [fake], which stays readable for what it was asked.
fn run(fake: FakeTmdb, names: &[&str], options: Options) -> (ProcessorRun, Rc<FakeTmdb>) {
    let fake = Rc::new(fake);
    let run = run_processor(Box::new(SharedTmdb(Rc::clone(&fake))), names, options);
    (run, fake)
}

fn with_strategy(naming_strategy: NamingStrategy) -> Options {
    Options {
        naming_strategy,
        ..Options::default()
    }
}

fn with_overrides(overrides: Overrides) -> Options {
    Options {
        overrides,
        ..Options::default()
    }
}

/// A show result with this confidence and nothing else (Kotlin's `MediaSearchResult.TvShow` gives 0.0 by default).
fn tv(title: &str, year: &str, tmdb_id: &str, match_confidence: f64) -> MediaSearchResult {
    show_result_with(
        title,
        Some(year),
        tmdb_id,
        ShowExtras {
            match_confidence,
            ..ShowExtras::default()
        },
    )
}

fn episode(show: &CanonicalShow, season: i32, number: i32, title: String) -> CanonicalEpisode {
    CanonicalEpisode {
        show: show.clone(),
        season,
        episode: number,
        title,
        last_episode: None,
    }
}

fn part(name: &str, order: i32, episodes: Vec<CanonicalEpisode>) -> EpisodeGroupPart {
    EpisodeGroupPart {
        name: name.to_string(),
        order,
        episodes,
    }
}

fn organized_is_empty(run: &ProcessorRun) -> bool {
    run.recorded.borrow().organized.is_empty()
}

fn organized_shows(run: &ProcessorRun) -> Vec<CanonicalShow> {
    run.recorded
        .borrow()
        .organized
        .values()
        .map(|media| match media {
            LibraryMedia::Episode(episode) => episode.show.clone(),
            LibraryMedia::Movie(movie) => panic!("not an episode: {movie}"),
        })
        .collect()
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

// --- IdLookupTest ---

// Live TMDB (October 2026): searching "hack" ranks CBS's Hack above the anime .hack, both from 2002.
fn hack_shows() -> Vec<MediaSearchResult> {
    vec![
        tv(".hack", "2002", "8864", 80.0),
        tv("Hack", "2002", "10457", 100.0),
    ]
}

fn hack_tmdb() -> FakeTmdb {
    FakeTmdb::new(hack_shows())
        .with_seasons("8864", vec![(1, 1..=28)])
        .with_seasons("10457", vec![(1, 1..=22)])
}

// TMDB movie 1721501 is titled "?", which plexify names "tmdb-1721501"; no search finds it by that.
fn question_mark() -> MediaSearchResult {
    movie_result_with("?", Some("2026"), "1721501", 0.0, &[])
}

const EPISODE_1: &str = "hack (2002) - S01E01 - Role Play.mkv";
const EPISODE_2: &str = "hack (2002) - S01E02 - Guardian.mkv";
const JELLYFIN_SHOW: &str = "hack (2002) [tmdbid-8864]/Season 01";

fn jellyfin(name: &str) -> String {
    format!("{JELLYFIN_SHOW}/{name}")
}

#[test]
fn an_episode_is_matched_by_the_tmdb_id_in_its_show_folder() {
    let (run, fake) = run(
        hack_tmdb(),
        &[&jellyfin(EPISODE_1), &jellyfin(EPISODE_2)],
        Options::default(),
    );

    assert_eq!(run.show_of(EPISODE_1).as_deref(), Some("8864"));
    assert_eq!(run.show_of(EPISODE_2).as_deref(), Some("8864"));
    // One lookup and one season fetch for the show, no search.
    let calls = fake.calls();
    assert_eq!(calls.id_lookups, strings(&["tmdb-8864"]));
    assert_eq!(calls.season_fetches, strings(&["8864:1"]));
    assert!(calls.searched_titles.is_empty());
}

#[test]
fn an_episode_is_matched_by_the_imdb_id_in_a_plex_show_folder() {
    let (run, fake) = run(
        hack_tmdb(),
        &[&format!(
            "hack (2002) {{imdb-tt8864}}/Season 01/{EPISODE_1}"
        )],
        with_strategy(NamingStrategy::Plex),
    );

    let matched = run.episode_of(EPISODE_1).expect("an episode").show;
    assert_eq!(
        matched,
        CanonicalShow {
            title: ".hack".to_string(),
            year: Some(2002),
            imdb_id: Some("tt8864".to_string()),
            tmdb_id: Some("8864".to_string()),
        }
    );
    // The IMDb ID came with the lookup.
    assert!(fake.calls().external_id_lookups.is_empty());
}

#[test]
fn an_episode_found_by_id_still_goes_through_the_episode_groups() {
    // TMDB keeps .hack as one season, which the release splits in two; CBS's Hack has a season 2.
    let show = CanonicalShow {
        title: ".hack".to_string(),
        year: Some(2002),
        imdb_id: None,
        tmdb_id: Some("8864".to_string()),
    };
    let cours = EpisodeGroup {
        name: "Seasons".to_string(),
        kind: EpisodeGroupType::Tv,
        parts: vec![
            part(
                "Season 1",
                1,
                (1..=12)
                    .map(|n| episode(&show, 1, n, format!("E{n}")))
                    .collect(),
            ),
            part(
                "Season 2",
                2,
                (13..=26)
                    .map(|n| episode(&show, 1, n, format!("E{n}")))
                    .collect(),
            ),
        ],
    };
    let mut fake = FakeTmdb::new(hack_shows())
        .with_seasons("8864", vec![(1, 1..=28)])
        .with_seasons("10457", vec![(1, 1..=22), (2, 1..=18)]);
    fake.episode_groups_of = Box::new(move |show| {
        if show.tmdb_id.as_deref() == Some("8864") {
            vec![cours.clone()]
        } else {
            Vec::new()
        }
    });

    let (run, _) = run(
        fake,
        &["hack (2002) [tmdbid-8864]/Season 02/hack (2002) - S02E01 - Unison.mkv"],
        Options::default(),
    );

    let matched = run
        .episode_of("hack (2002) - S02E01 - Unison.mkv")
        .expect("an episode");
    assert_eq!(matched.show.tmdb_id.as_deref(), Some("8864"));
    assert_eq!((matched.season, matched.episode), (1, 13));
}

#[test]
fn a_show_found_by_id_has_no_runner_up_for_a_season_it_lacks() {
    let (run, fake) = run(
        hack_tmdb(),
        &["hack (2002) [tmdbid-8864]/Season 03/hack (2002) - S03E01 - X.mkv"],
        Options::default(),
    );

    assert!(organized_is_empty(&run));
    assert_eq!(run.stats.skipped(), 1);
    assert_eq!(fake.calls().season_fetches, strings(&["8864:3"]));
}

#[test]
fn a_dot_closing_the_source_folder_is_the_folder_name_the_file_is_read_with() {
    // Kotlin cuts a path's text for its parent, so the file's folder is `Season 01/.`, named ".", and the folder above
    // it is `Season 01`: neither gives the season or the show's ID, so the title is searched (found in the review of
    // PR #172; Rust's own `Path::parent` would drop the dot and read both).
    let (run, fake) = run(
        hack_tmdb(),
        &["hack (2002) - 01.mkv"],
        Options {
            dir_name: Some("hack (2002) [tmdbid-8864]/Season 01/.".to_string()),
            ..Options::default()
        },
    );

    let calls = fake.calls();
    assert!(
        calls.id_lookups.is_empty(),
        "{:?}\n{}",
        calls.id_lookups,
        run.output.join("\n")
    );
    assert_eq!(calls.searched_titles, strings(&["hack"]));
    assert!(
        run.output
            .iter()
            .any(|line| line.contains("No season number found in filenames")),
        "{}",
        run.output.join("\n")
    );
}

#[test]
fn a_movie_named_by_its_id_reads_back_to_that_movie() {
    let name = "tmdb-1721501 (2026) - [1080p] [WEB-DL].mkv";
    let fake = FakeTmdb {
        id_records: vec![question_mark()],
        ..FakeTmdb::default()
    };

    let (run, fake) = run(
        fake,
        &[&format!("tmdb-1721501 (2026)/{name}")],
        with_strategy(NamingStrategy::Plex),
    );

    assert_eq!(run.movie_of(name).as_deref(), Some("1721501"));
    assert!(fake.calls().searched_titles.is_empty());
}

#[test]
fn a_jellyfin_movie_named_by_its_id_reads_back_by_its_tag() {
    let name = "tmdb-1721501 (2026) [tmdbid-1721501] - [1080p] [WEB-DL].mkv";
    let fake = FakeTmdb {
        id_records: vec![question_mark()],
        ..FakeTmdb::default()
    };

    let (run, _) = run(
        fake,
        &[&format!("tmdb-1721501 (2026) [tmdbid-1721501]/{name}")],
        Options::default(),
    );

    assert_eq!(run.movie_of(name).as_deref(), Some("1721501"));
}

#[test]
fn a_title_that_only_looks_like_a_plexify_id_name_is_searched() {
    // Movie 123 has a usable title, so plexify would never have named it "tmdb-123".
    let real = movie_result_with("tmdb-123", Some("2020"), "555", 100.0, &[]);
    let other = movie_result_with("The Lord of the Rings", Some("2020"), "123", 0.0, &[]);
    let fake = FakeTmdb {
        id_records: vec![other],
        ..FakeTmdb::new(vec![real])
    };

    let (run, fake) = run(fake, &["tmdb-123 (2020).mkv"], Options::default());

    assert_eq!(run.movie_of("tmdb-123 (2020).mkv").as_deref(), Some("555"));
    assert_eq!(fake.calls().searched_titles, strings(&["tmdb 123"]));
}

#[test]
fn an_id_tmdb_no_longer_has_falls_back_to_the_title_search() {
    let (run, fake) = run(
        hack_tmdb(),
        &[&format!("hack (2002) [tmdbid-99999]/Season 01/{EPISODE_1}")],
        Options::default(),
    );

    let calls = fake.calls();
    assert_eq!(calls.id_lookups, strings(&["tmdb-99999"]));
    assert_eq!(calls.searched_titles, strings(&["hack"]));
    assert_eq!(run.show_of(EPISODE_1).as_deref(), Some("10457"));
}

#[test]
fn an_id_whose_year_contradicts_the_paths_falls_back_to_the_title_search() {
    let (run, fake) = run(
        hack_tmdb(),
        &["hack (1990) [tmdbid-8864]/Season 01/hack (1990) - S01E01 - Pilot.mkv"],
        Options::default(),
    );

    assert_eq!(fake.calls().searched_titles, strings(&["hack"]));
    assert!(organized_is_empty(&run));
}

#[test]
fn a_title_override_searches_the_title_instead_of_the_id() {
    let (run, fake) = run(
        hack_tmdb(),
        &[&jellyfin(EPISODE_1)],
        with_overrides(Overrides {
            title: Some("hack".to_string()),
            ..Overrides::default()
        }),
    );

    assert!(fake.calls().id_lookups.is_empty());
    assert_eq!(run.show_of(EPISODE_1).as_deref(), Some("10457"));
}

#[test]
fn a_year_override_searches_the_title_instead_of_the_id() {
    let (run, fake) = run(
        hack_tmdb(),
        &[&jellyfin(EPISODE_1)],
        with_overrides(Overrides {
            year: Some("2002".to_string()),
            ..Overrides::default()
        }),
    );

    assert!(fake.calls().id_lookups.is_empty());
    assert_eq!(run.show_of(EPISODE_1).as_deref(), Some("10457"));
}

#[test]
fn a_failed_id_lookup_fails_the_file_and_is_tried_again_for_the_next_one() {
    let fake = FakeTmdb {
        id_lookup_failure: Some(MetadataError::new(
            ErrorKind::Timeout,
            "TMDB request timed out looking up show tmdb-8864",
        )),
        ..hack_tmdb()
    };

    let (run, fake) = run(
        fake,
        &[&jellyfin(EPISODE_1), &jellyfin(EPISODE_2)],
        Options::default(),
    );

    assert!(organized_is_empty(&run));
    assert_eq!(run.stats.failed(), 2);
    let calls = fake.calls();
    assert_eq!(calls.id_lookups, strings(&["tmdb-8864", "tmdb-8864"]));
    assert!(calls.searched_titles.is_empty());
}

#[test]
fn shows_whose_names_clean_alike_keep_their_own_seasons() {
    // Both library folders read "hack (2002)": the first file's show must not place the other's season 1.
    let cbs_episode = "Hack (2002) - S01E01 - Pilot.mkv";

    let (run, _) = run(
        hack_tmdb(),
        &[
            &jellyfin(EPISODE_1),
            &format!("Hack (2002) [tmdbid-10457]/Season 01/{cbs_episode}"),
        ],
        Options::default(),
    );

    assert_eq!(run.show_of(EPISODE_1).as_deref(), Some("8864"));
    assert_eq!(run.show_of(cbs_episode).as_deref(), Some("10457"));
}

#[test]
fn a_tag_naming_another_title_gives_way_to_the_title_search() {
    let breaking_bad = tv("Breaking Bad", "2008", "1396", 100.0);
    let game_of_thrones = tv("Game of Thrones", "2011", "1399", 0.0);
    let name = "Breaking.Bad.S01E01.720p.HDTV [tmdbid-1399].mkv";
    let fake = FakeTmdb {
        id_records: vec![game_of_thrones],
        ..FakeTmdb::new(vec![breaking_bad]).with_seasons("1396", vec![(1, 1..=7)])
    };

    let (run, fake) = run(fake, &[name], Options::default());

    assert_eq!(fake.calls().id_lookups, strings(&["tmdb-1399"]));
    assert_eq!(run.show_of(name).as_deref(), Some("1396"));
}

#[test]
fn an_arc_release_found_by_id_takes_the_season_its_title_names() {
    // TMDB tags the arc's own title with its season; no search finds the show here, only the ID.
    let demon_slayer = show_result_with(
        "Demon Slayer: Kimetsu no Yaiba",
        Some("2019"),
        "85937",
        ShowExtras {
            match_confidence: 0.0,
            original_title: None,
            alternative_titles: &["Kimetsu no Yaiba", "Kimetsu no Yaiba: Yuukaku-hen"],
            season_titles: &[("Kimetsu no Yaiba: Yuukaku-hen", 3)],
        },
    );
    let name = "[Group] Kimetsu no Yaiba Yuukaku-hen - 01 [1080p].mkv";
    let fake = FakeTmdb {
        id_records: vec![demon_slayer],
        ..FakeTmdb::default().with_seasons("85937", vec![(1, 1..=26), (3, 1..=11)])
    };

    let (run, _) = run(
        fake,
        &[&format!(
            "Kimetsu no Yaiba Yuukaku-hen [tmdbid-85937]/{name}"
        )],
        Options::default(),
    );

    let matched = run.episode_of(name).expect("an episode");
    assert_eq!(matched.show.tmdb_id.as_deref(), Some("85937"));
    assert_eq!((matched.season, matched.episode), (3, 1));
}

// --- EpisodeFallbackTest ---

// Two same-titled shows and no year in the filenames: the older one ranks first.
fn search_results() -> Vec<MediaSearchResult> {
    vec![
        tv("Ghosts", "2019", "1", 100.0),
        tv("Ghosts", "2021", "2", 90.0),
    ]
}

/// The season and episode TMDB numbers the file as (Kotlin: `tmdbNumberOf`).
fn tmdb_number_of(run: &ProcessorRun, file_name: &str) -> Option<(i32, i32)> {
    run.episode_of(file_name)
        .map(|episode| (episode.season, episode.episode))
}

#[test]
fn falls_back_to_a_runner_up_show_when_the_best_match_lacks_the_season() {
    let fake = FakeTmdb::new(search_results())
        .with_seasons("1", vec![(1, 1..=6)])
        .with_seasons("2", vec![(4, 1..=8)]);

    let (run, fake) = run(
        fake,
        &["Ghosts.S04E01.1080p.WEB.mkv", "Ghosts.S04E02.1080p.WEB.mkv"],
        Options::default(),
    );

    assert_eq!(
        run.show_of("Ghosts.S04E01.1080p.WEB.mkv").as_deref(),
        Some("2")
    );
    assert_eq!(
        run.show_of("Ghosts.S04E02.1080p.WEB.mkv").as_deref(),
        Some("2")
    );
    // Each show's season is fetched once; the second file reuses the season's show and cache.
    assert_eq!(fake.calls().season_fetches, strings(&["1:4", "2:4"]));
}

#[test]
fn keeps_the_best_match_when_it_has_the_season_but_not_the_episode() {
    let fake = FakeTmdb::new(search_results())
        .with_seasons("1", vec![(4, 1..=8)])
        .with_seasons("2", vec![(4, 1..=10)]);

    let (run, fake) = run(fake, &["Ghosts.S04E10.1080p.WEB.mkv"], Options::default());

    assert!(organized_is_empty(&run));
    assert_eq!(run.stats.skipped(), 1);
    assert_eq!(fake.calls().season_fetches, strings(&["1:4"]));
}

#[test]
fn does_not_switch_shows_when_the_season_failed_to_load() {
    let fake = FakeTmdb {
        failing_seasons: strings(&["1:4"]),
        ..FakeTmdb::new(search_results())
            .with_seasons("1", vec![(4, 1..=8)])
            .with_seasons("2", vec![(4, 1..=8)])
    };

    let (run, fake) = run(fake, &["Ghosts.S04E01.1080p.WEB.mkv"], Options::default());

    assert!(organized_is_empty(&run));
    assert_eq!(run.stats.failed(), 1);
    assert_eq!(fake.calls().season_fetches, strings(&["1:4"]));
}

#[test]
fn fails_the_file_when_the_runner_ups_season_fails_to_load() {
    let fake = FakeTmdb {
        failing_seasons: strings(&["2:4"]),
        ..FakeTmdb::new(search_results())
            .with_seasons("1", vec![(1, 1..=6)])
            .with_seasons("2", vec![(4, 1..=8)])
    };

    let (run, _) = run(fake, &["Ghosts.S04E01.1080p.WEB.mkv"], Options::default());

    assert!(organized_is_empty(&run));
    assert_eq!(run.stats.failed(), 1);
    assert_eq!(run.stats.skipped(), 0);
}

#[test]
fn skips_the_file_when_no_candidate_has_the_episode() {
    let fake = FakeTmdb::new(search_results())
        .with_seasons("1", vec![(1, 1..=6)])
        .with_seasons("2", vec![(4, 1..=8)]);

    let (run, _) = run(fake, &["Ghosts.S04E12.1080p.WEB.mkv"], Options::default());

    assert!(organized_is_empty(&run));
    assert_eq!(run.stats.skipped(), 1);
}

#[test]
fn falls_back_to_a_same_titled_show_of_the_same_year() {
    let results = vec![
        tv("Ghosts", "2019", "1", 100.0),
        tv("Ghosts", "2019", "2", 100.0),
    ];
    let fake = FakeTmdb::new(results)
        .with_seasons("1", vec![(1, 1..=6)])
        .with_seasons("2", vec![(4, 1..=8)]);

    let (run, _) = run(fake, &["Ghosts.S04E01.1080p.WEB.mkv"], Options::default());

    assert_eq!(
        run.show_of("Ghosts.S04E01.1080p.WEB.mkv").as_deref(),
        Some("2")
    );
}

#[test]
fn does_not_fall_back_to_a_show_with_a_merely_similar_title() {
    // "Gates" clears the confidence minimum for "Gate" on similarity and provider confidence,
    // and has the season the release numbers (split-cour anime, no episode group), but it is
    // a different show.
    let results = vec![
        tv("Gate", "2015", "1", 100.0),
        tv("Gates", "2018", "2", 80.0),
    ];
    let fake = FakeTmdb::new(results)
        .with_seasons("1", vec![(1, 1..=24)])
        .with_seasons("2", vec![(1, 1..=10), (2, 1..=10)]);

    let (run, fake) = run(fake, &["Gate_S2_[01]_[1080p].mkv"], Options::default());

    assert!(organized_is_empty(&run));
    assert_eq!(run.stats.skipped(), 1);
    assert_eq!(fake.calls().season_fetches, strings(&["1:2"]));
}

#[test]
fn does_not_fall_back_to_a_same_titled_show_that_premiered_after_the_filename_year() {
    // Ghosts (2021) scores exactly the confidence minimum against a 2019 filename year, but a
    // show that started two years later cannot hold a 2019 release.
    let results = vec![
        tv("Ghosts", "2019", "1", 100.0),
        tv("Ghosts", "2021", "2", 100.0),
    ];
    let fake = FakeTmdb::new(results)
        .with_seasons("1", vec![(1, 1..=6)])
        .with_seasons("2", vec![(4, 1..=8)]);

    let (run, fake) = run(fake, &["Ghosts (2019) - S04E01.mkv"], Options::default());

    assert!(organized_is_empty(&run));
    assert_eq!(fake.calls().season_fetches, strings(&["1:4"]));
}

#[test]
fn one_season_never_splits_across_runner_up_shows() {
    let mut results = search_results();
    results.push(tv("Ghosts", "2023", "3", 80.0));
    // Show 2 has only E01-E02 of season 4, show 3 has E01-E10: matched per file, E01 and E05
    // would land in different shows. Whichever file comes first decides the season's show.
    let fake = FakeTmdb::new(results)
        .with_seasons("1", vec![(1, 1..=6)])
        .with_seasons("2", vec![(4, 1..=2)])
        .with_seasons("3", vec![(4, 1..=10)]);

    let (run, _) = run(
        fake,
        &["Ghosts.S04E01.1080p.WEB.mkv", "Ghosts.S04E05.1080p.WEB.mkv"],
        Options::default(),
    );

    let shows: Vec<Option<String>> = organized_shows(&run)
        .into_iter()
        .map(|show| show.tmdb_id)
        .collect();
    assert!(!shows.is_empty());
    assert_eq!(
        shows.iter().collect::<HashSet<_>>().len(),
        1,
        "season 4 split across shows {shows:?}"
    );
}

#[test]
fn tries_at_most_three_runner_up_shows() {
    // Five same-titled shows and no year in the filenames: they rank by provider confidence, show 1 first.
    // Only the third runner-up has season 4, and only the fourth has season 5.
    let results = (1..=5)
        .map(|n| {
            tv(
                "Ghosts",
                &(2014 + n).to_string(),
                &n.to_string(),
                105.0 - 5.0 * f64::from(n),
            )
        })
        .collect();
    let fake = FakeTmdb::new(results)
        .with_seasons("1", vec![(1, 1..=6)])
        .with_seasons("4", vec![(4, 1..=8)])
        .with_seasons("5", vec![(5, 1..=8)]);

    let (run, fake) = run(
        fake,
        &["Ghosts.S04E01.1080p.WEB.mkv", "Ghosts.S05E01.1080p.WEB.mkv"],
        Options::default(),
    );

    assert_eq!(
        run.show_of("Ghosts.S04E01.1080p.WEB.mkv").as_deref(),
        Some("4")
    );
    assert_eq!(run.show_of("Ghosts.S05E01.1080p.WEB.mkv"), None);
    assert_eq!(run.stats.skipped(), 1);
    // MatchScoring.MAX_FALLBACK_SHOWS: show 5, the fourth runner-up, is never asked for season 5.
    assert_eq!(
        fake.calls().season_fetches,
        strings(&["1:4", "2:4", "3:4", "4:4", "1:5", "2:5", "3:5", "4:5"])
    );
}

#[test]
fn the_default_season_warning_is_printed_once_per_folder() {
    let fake = FakeTmdb::new(vec![show_result("Gate", Some("2015"), "62745")])
        .with_seasons("62745", vec![(1, 1..=24)]);

    let (run, _) = run(
        fake,
        &[
            "First Release/Gate_[01]_[720p].mkv",
            "First Release/Gate_[02]_[720p].mkv",
            "Second Release/Gate_[03]_[720p].mkv",
        ],
        Options::default(),
    );

    assert_eq!(run.recorded.borrow().organized.len(), 3);
    assert_eq!(
        run.output
            .iter()
            .filter(|line| line.contains("defaulting to Season 1"))
            .count(),
        2
    );
}

#[test]
fn a_multi_episode_file_gets_the_whole_range_and_both_titles() {
    let fake = FakeTmdb::new(search_results()).with_seasons("1", vec![(1, 1..=6)]);

    let (run, fake) = run(
        fake,
        &["Ghosts.S01E01E02.1080p.WEB.mkv"],
        Options::default(),
    );

    let episode = run
        .episode_of("Ghosts.S01E01E02.1080p.WEB.mkv")
        .expect("an episode");
    assert_eq!(episode.episode, 1);
    assert_eq!(episode.last_episode, Some(2));
    assert_eq!(episode.title, "Episode 1 & Episode 2");
    // The range costs no extra fetch: both episodes come from the cached season.
    assert_eq!(fake.calls().season_fetches, strings(&["1:1"]));
}

#[test]
fn a_range_running_past_the_season_is_filed_as_its_first_episode() {
    let fake = FakeTmdb::new(search_results()).with_seasons("1", vec![(1, 1..=6)]);

    let (run, _) = run(
        fake,
        &["Ghosts.S01E06-E07.1080p.WEB.mkv"],
        Options::default(),
    );

    let episode = run
        .episode_of("Ghosts.S01E06-E07.1080p.WEB.mkv")
        .expect("an episode");
    assert_eq!(episode.episode, 6);
    assert_eq!(episode.last_episode, None);
    assert_eq!(episode.title, "Episode 6");
}

#[test]
fn a_runner_up_show_picked_by_the_fallback_gets_its_external_ids() {
    let fake = FakeTmdb::new(search_results())
        .with_seasons("1", vec![(1, 1..=6)])
        .with_seasons("2", vec![(4, 1..=8)]);

    // The Plex template uses {imdbid}, so matched shows get their IMDb ID looked up.
    let (run, fake) = run(
        fake,
        &["Ghosts.S04E01.1080p.WEB.mkv", "Ghosts.S04E02.1080p.WEB.mkv"],
        with_strategy(NamingStrategy::Plex),
    );

    let imdb_ids: Vec<Option<String>> = organized_shows(&run)
        .into_iter()
        .map(|show| show.imdb_id)
        .collect();
    assert_eq!(
        imdb_ids,
        vec![Some("tt2".to_string()), Some("tt2".to_string())]
    );
    // Once for the best match when the show is matched, once for the runner-up when it takes the season.
    assert_eq!(fake.calls().external_id_lookups, strings(&["1", "2"]));
}

// TMDB's Durarara!! (42410): x2 Shou, Ten and Ketsu are one 36-episode season 2, and its "TV cour"
// group splits them into cours with the x.5 specials slotted in where they belong (as of 2026-10).
fn durarara() -> Vec<MediaSearchResult> {
    vec![tv("Durarara!!", "2010", "42410", 100.0)]
}

fn durarara_cours(show: &CanonicalShow) -> Vec<EpisodeGroup> {
    let ep =
        |season: i32, number: i32| episode(show, season, number, format!("S{season}E{number}"));
    let range = |season: i32, numbers: std::ops::RangeInclusive<i32>| {
        numbers.map(|n| ep(season, n)).collect::<Vec<_>>()
    };
    vec![EpisodeGroup {
        name: "TV cour".to_string(),
        kind: EpisodeGroupType::Production,
        parts: vec![
            part(
                "Durarara!!",
                1,
                [
                    range(1, 1..=12),
                    vec![ep(0, 1)],
                    range(1, 13..=24),
                    vec![ep(0, 2)],
                ]
                .concat(),
            ),
            part(
                "Durarara!!x2 Shou",
                2,
                [range(2, 1..=4), vec![ep(0, 3)], range(2, 5..=12)].concat(),
            ),
            part(
                "Durarara!!x2 Ten",
                3,
                [vec![ep(2, 13), ep(0, 4)], range(2, 14..=24)].concat(),
            ),
            part(
                "Durarara!!x2 Ketsu",
                4,
                [range(2, 25..=31), vec![ep(0, 5)], range(2, 32..=36)].concat(),
            ),
        ],
    }]
}

#[test]
fn a_special_inside_a_cour_does_not_shift_the_cours_episodes() {
    let mut fake = FakeTmdb::new(durarara()).with_seasons("42410", vec![(1, 1..=24), (2, 1..=36)]);
    fake.episode_groups_of = Box::new(durarara_cours);

    let (run, _) = run(
        fake,
        &[
            "Durarara!! - S03E01.mkv",
            "Durarara!! - S03E02.mkv",
            "Durarara!! - S04E08.mkv",
            "Durarara!! - S04E12.mkv",
        ],
        Options::default(),
    );

    // The release numbers a cour's broadcast episodes; "Romanticist's Chaka-Poko" (S00E04) and
    // "Dufufufu!!" (S00E05) are x.5 specials with no number of their own.
    let numbers: Vec<Option<(i32, i32)>> = ["S03E01", "S03E02", "S04E08", "S04E12"]
        .iter()
        .map(|it| tmdb_number_of(&run, &format!("Durarara!! - {it}.mkv")))
        .collect();
    assert_eq!(
        numbers,
        vec![Some((2, 13)), Some((2, 14)), Some((2, 32)), Some((2, 36))]
    );
}

#[test]
fn specials_inside_a_season_the_provider_has_keep_counting() {
    // TMDB's Texhnolyze (8838) has 20 episodes in season 1 and keeps two DVD episodes as specials; its
    // "Animax Order" counts them, as TheTVDB's 22-episode season 1 does: S01E21 is TMDB's S01E19.
    let texhnolyze = vec![tv("Texhnolyze", "2003", "8838", 100.0)];
    let mut fake = FakeTmdb::new(texhnolyze).with_seasons("8838", vec![(1, 1..=20)]);
    fake.episode_groups_of = Box::new(|show| {
        let ep =
            |season: i32, number: i32| episode(show, season, number, format!("S{season}E{number}"));
        let episodes = (1..=18)
            .map(|n| ep(1, n))
            .chain([ep(0, 2), ep(0, 3)])
            .chain((19..=20).map(|n| ep(1, n)))
            .collect();
        vec![EpisodeGroup {
            name: "Animax Order".to_string(),
            kind: EpisodeGroupType::Production,
            parts: vec![part("Season 1", 1, episodes)],
        }]
    });

    let (run, _) = run(fake, &["Texhnolyze - S01E21.mkv"], Options::default());

    assert_eq!(
        tmdb_number_of(&run, "Texhnolyze - S01E21.mkv"),
        Some((1, 19))
    );
}

#[test]
fn each_release_season_of_one_show_keeps_its_own_show() {
    let fake = FakeTmdb::new(search_results())
        .with_seasons("1", vec![(1, 1..=6)])
        .with_seasons("2", vec![(4, 1..=8)]);

    let (run, _) = run(
        fake,
        &["Ghosts.S01E01.1080p.WEB.mkv", "Ghosts.S04E01.1080p.WEB.mkv"],
        Options::default(),
    );

    // Season 1 is placed in the best match, season 4 in the runner-up: neither placement carries over.
    assert_eq!(
        run.show_of("Ghosts.S01E01.1080p.WEB.mkv").as_deref(),
        Some("1")
    );
    assert_eq!(
        run.show_of("Ghosts.S04E01.1080p.WEB.mkv").as_deref(),
        Some("2")
    );
}

// Provider season 1 split into three release seasons of 8.
fn thirds(show: &CanonicalShow) -> Vec<EpisodeGroup> {
    let episodes: Vec<CanonicalEpisode> = (1..=24)
        .map(|n| episode(show, 1, n, format!("Episode {n}")))
        .collect();
    vec![EpisodeGroup {
        name: "Cours".to_string(),
        kind: EpisodeGroupType::Tv,
        parts: vec![
            part("Cour 1", 1, episodes[..8].to_vec()),
            part("Cour 2", 2, episodes[8..16].to_vec()),
            part("Cour 3", 3, episodes[16..].to_vec()),
        ],
    }]
}

#[test]
fn an_episode_group_notice_is_printed_once_per_show_and_season() {
    let mut fake = FakeTmdb::new(vec![show_result("Gate", Some("2015"), "62745")])
        .with_seasons("62745", vec![(1, 1..=24)])
        .with_seasons("42410", vec![(1, 1..=24)]);
    fake.episode_groups_of = Box::new(thirds);
    fake.results_by_title = vec![(
        "durarara".to_string(),
        vec![show_result("Durarara", Some("2010"), "42410")],
    )];

    let (run, _) = run(
        fake,
        &[
            "Gate - S02E01.mkv",
            "Gate - S02E02.mkv",
            "Gate - S03E01.mkv",
            "Durarara - S02E01.mkv",
        ],
        Options::default(),
    );

    assert_eq!(run.recorded.borrow().organized.len(), 4);
    let notices: Vec<&str> = run
        .output
        .iter()
        .filter(|line| line.contains("mapped through episode group"))
        .map(|line| {
            let line = line.trim();
            line.split_once(" mapped")
                .map_or(line, |(before, _)| before)
        })
        .collect();
    assert_eq!(
        notices,
        vec![
            "Season 2 of 'Durarara'",
            "Season 2 of 'Gate'",
            "Season 3 of 'Gate'"
        ]
    );
}

// --- AliasLookupTest ---

/// TMDB's body for an ID or path it doesn't know, sent with HTTP 404.
const TMDB_NOT_FOUND: &str = r#"{"success":false,"status_code":34,"status_message":"The resource you requested could not be found."}"#;

/// TMDB's answers for "spice and wolf" (October 2026): the 2008 series by its own title, and the 2024 one, which is
/// "Spice and Wolf (2024)" only by an alias. Notes every alternative-titles path it is asked.
struct SpiceAndWolf {
    alias_lookups: Rc<RefCell<Vec<String>>>,
}

impl Transport for SpiceAndWolf {
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        let path = format!("/3/{}", request.encoded_path());
        let (status, body) = match path.as_str() {
            "/3/search/multi" => (
                200,
                r#"{"results": [
                    {"media_type": "tv", "id": 26707, "name": "Spice and Wolf", "original_name": "狼と香辛料", "first_air_date": "2008-01-09"},
                    {"media_type": "tv", "id": 229676, "name": "Spice and Wolf: MERCHANT MEETS THE WISE WOLF", "original_name": "狼と香辛料 MERCHANT MEETS THE WISE WOLF", "first_air_date": "2024-04-02"}
                ]}"#,
            ),
            "/3/tv/229676/alternative_titles" => {
                self.alias_lookups.borrow_mut().push(path.clone());
                (
                    200,
                    r#"{"id": 229676, "results": [{"iso_3166_1": "US", "title": "Spice and Wolf (2024)", "type": ""}]}"#,
                )
            }
            _ => {
                if path.ends_with("/alternative_titles") {
                    self.alias_lookups.borrow_mut().push(path.clone());
                }
                (404, TMDB_NOT_FOUND)
            }
        };
        Ok(HttpResponse {
            status,
            headers: vec![("Content-Type".to_string(), "application/json".to_string())],
            body: body.as_bytes().to_vec(),
        })
    }
}

/// The real provider over [SpiceAndWolf], with a user's API key (Kotlin: `mockProvider` with `keyCredentials`).
fn spice_and_wolf(alias_lookups: &Rc<RefCell<Vec<String>>>) -> TmdbProvider {
    let credentials = TmdbCredentials {
        api_key: Some("secret-key".to_string()),
        access_token: None,
        source: Source::User,
    };
    TmdbProvider::new(TmdbHttp::new(
        credentials,
        TmdbTimeouts::default(),
        Box::new(SpiceAndWolf {
            alias_lookups: Rc::clone(alias_lookups),
        }),
    ))
}

// Kotlin runs these within `capped` (10 s of real time), so a hang fails the test; nothing here waits, so there is
// no counterpart.

#[test]
fn a_remake_known_by_an_alias_beats_an_exact_title_from_an_earlier_year() {
    let alias_lookups = Rc::new(RefCell::new(Vec::new()));

    let run = run_processor(
        Box::new(spice_and_wolf(&alias_lookups)),
        &["Spice.and.Wolf.2024.S01E02.1080p.WEB-DL.mkv"],
        Options::default(),
    );

    assert_eq!(
        *alias_lookups.borrow(),
        strings(&["/3/tv/229676/alternative_titles"])
    );
    assert!(
        run.output
            .iter()
            .any(|line| line.contains("Matched show:") && line.contains("[tmdbid-229676]")),
        "{}",
        run.output.join("\n")
    );
}

#[test]
fn an_exact_title_no_alias_can_beat_looks_up_none() {
    let alias_lookups = Rc::new(RefCell::new(Vec::new()));

    // With the file from 2008, the first series scores 25, and no alias can save the 2024 one: a show that started
    // 16 years after the file's year contradicts it.
    let run = run_processor(
        Box::new(spice_and_wolf(&alias_lookups)),
        &["Spice.and.Wolf.2008.S01E02.1080p.BluRay.mkv"],
        Options::default(),
    );

    assert!(alias_lookups.borrow().is_empty());
    assert!(
        run.output
            .iter()
            .any(|line| line.contains("Matched show:") && line.contains("[tmdbid-26707]")),
        "{}",
        run.output.join("\n")
    );
}

// --- Pinned in the port: Kotlin behavior that no Kotlin test checks, found by the Phase 4 mutation check ---

/// How many lines of [run]'s output contain [text].
fn lines_with(run: &ProcessorRun, text: &str) -> usize {
    run.output.iter().filter(|line| line.contains(text)).count()
}

#[test]
fn a_show_no_search_matched_is_reported_once_for_all_its_files() {
    // ShowMatcher.findOrFetchShows marks a show that matched nothing (markShowUnmatched), so its next file neither
    // ranks nor reports it again.
    let (run, _) = run(
        FakeTmdb::new(Vec::new()),
        &["Xqzv.S01E01.mkv", "Xqzv.S01E02.mkv"],
        Options::default(),
    );

    assert_eq!(
        lines_with(&run, "No match for 'xqzv': providers returned no results."),
        1,
        "{}",
        run.output.join("\n")
    );
    assert_eq!(run.stats.skipped(), 2);
}

#[test]
fn an_id_in_the_path_that_names_no_show_is_reported_once_for_all_its_files() {
    // ShowMatcher.findShowById marks the ID's key unmatched, so the show's next file goes straight to the title.
    let fake = FakeTmdb::new(vec![show_result("Show", Some("2002"), "1")])
        .with_seasons("1", vec![(1, 1..=2)]);
    let (run, _) = run(
        fake,
        &[
            "Show (2002) [tmdbid-999]/Season 01/Show (2002) - S01E01.mkv",
            "Show (2002) [tmdbid-999]/Season 01/Show (2002) - S01E02.mkv",
        ],
        Options::default(),
    );

    assert_eq!(
        lines_with(&run, "No show has the ID tmdb-999 in the path"),
        1,
        "{}",
        run.output.join("\n")
    );
    assert_eq!(
        run.show_of("Show (2002) - S01E02.mkv").as_deref(),
        Some("1")
    );
}

#[test]
fn a_title_named_by_an_id_from_another_year_is_searched_by_title() {
    // MatchSearch.rankById: an ID read from a title ("tmdb-1721501") holds only when the record's year doesn't
    // contradict the name's.
    let (run, _) = run(
        FakeTmdb::new(vec![movie_result_with(
            "?",
            Some("2026"),
            "1721501",
            100.0,
            &[],
        )]),
        &["tmdb-1721501 (2020)/tmdb-1721501 (2020) - [1080p] [WEB-DL].mkv"],
        Options::default(),
    );

    assert_eq!(
        lines_with(
            &run,
            "Warning: the ID tmdb-1721501 in the path is the movie '?' (2026), not from 2020; matching by title"
        ),
        1,
        "{}",
        run.output.join("\n")
    );
    assert_eq!(
        run.movie_of("tmdb-1721501 (2020) - [1080p] [WEB-DL].mkv"),
        None
    );
}

#[test]
fn a_year_read_into_the_title_must_score_higher_than_the_first_match() {
    // MatchSearch.withYearInTitle: the reading with the year in the title wins only when it scores higher; at the same
    // score the first search's match stands.
    let mut fake = FakeTmdb::new(vec![movie_result_with("Solaris", None, "1", 100.0, &[])]);
    fake.results_by_title = vec![(
        "solaris 1972".to_string(),
        vec![movie_result_with("Solaris 1972", None, "2", 100.0, &[])],
    )];
    let (run, _) = run(fake, &["Solaris.1972.mkv"], Options::default());

    assert_eq!(
        run.movie_of("Solaris.1972.mkv").as_deref(),
        Some("1"),
        "{}",
        run.output.join("\n")
    );
}

#[test]
fn a_multi_episode_file_whose_episodes_are_not_consecutive_is_filed_as_its_first() {
    // EpisodeResolver.extendToRange keeps the range only when each episode is the one after the last: here the
    // episode group places E01 at S01E13 and E02 at S01E15.
    let mut fake = FakeTmdb::new(vec![show_result("Gate", Some("2015"), "1")])
        .with_seasons("1", vec![(1, 1..=12)]);
    fake.episode_groups_of = Box::new(|show| {
        let ep = |number: i32| episode(show, 1, number, format!("Episode {number}"));
        vec![EpisodeGroup {
            name: "Cours".to_string(),
            kind: EpisodeGroupType::Tv,
            parts: vec![
                part("Season 1", 1, (1..=12).map(ep).collect()),
                part("Season 2", 2, vec![ep(13), ep(15)]),
            ],
        }]
    });
    let (run, _) = run(fake, &["Gate.S02E01E02.720p.mkv"], Options::default());

    let filed = run
        .episode_of("Gate.S02E01E02.720p.mkv")
        .expect("the file is organized");
    assert_eq!(
        (filed.season, filed.episode, filed.last_episode),
        (1, 13, None),
        "{}",
        run.output.join("\n")
    );
    assert_eq!(lines_with(&run, "is not the episode after S01E13"), 1);
}
