//! The golden transcripts (Kotlin: `TranscriptTest`, scenario for scenario): everything the processor prints for a
//! scenario, concise and verbose, ending with the run's counts as the CLI's `Done:` line gives them. The expected
//! lines are Kotlin's, from `testdata/transcripts/transcripts.json` (written by the Kotlin test
//! `TranscriptExportTest`). Files go through the real organizer in test mode, so the transcripts carry the library
//! paths and outcomes the user sees.

mod files;
mod processor;
mod support;

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::OnceLock;

use plexify::core::processor::Overrides;
use plexify::data::{ErrorKind, MetadataError};
use plexify::domain::model::{
    CanonicalEpisode, CanonicalShow, EpisodeGroup, EpisodeGroupPart, EpisodeGroupType,
    MediaSearchResult, ParsedMediaInfo,
};
use plexify::domain::naming::strategy::NamingStrategy;
use plexify::files::fs::PlatformFileSystem;
use plexify::files::organizer::{
    DefaultFileOrganizer, FileOrganizer, LibraryMedia, OperationMode, OrganizeOutcome,
};
use plexify::files::path::join;
use processor::{
    FakeTmdb, Options, ProcessorRun, RecordingOrganizer, SharedTmdb, ShowExtras, captured,
    movie_result, movie_result_with, run_processor, show_result, show_result_with, temporary_root,
};
use serde_json::Value;
use support::export;

/// Every transcript ported here, by its Kotlin test name; each must be in the export, and the export has no other.
const PORTED: [&str; 24] = [
    "a movie found by search",
    "a show found by the ID in its folder",
    "an ID in the path naming another movie gives way to the title",
    "movies by the ID in their path or by a title that matches nothing confidently",
    "a runner-up show takes a season the best match lacks",
    "an episode group maps a cour onto the provider's season",
    "an arc title names the season",
    "an arc no season title places is skipped",
    "a number closing the title is the season",
    "a film missing from the first results is found with the year",
    "a year closing a movie name is read as part of its title",
    "a season that fails to load fails the file",
    "an IMDb lookup that fails fails the file",
    "a search that fails fails the file",
    "a second file for a target taken in this run is skipped",
    "a file whose target holds another file is skipped",
    "files already in their place in the library are left there",
    "a title no reading of its year matches is reported after the last search",
    "a movie the year set by the user rules out is reported after the search with the year",
    "files with no match are skipped",
    "with overwrite a file replaces another at its target",
    "a file the organizer fails on fails",
    "source paths that are missing or hold no media",
    "a broken symlink fails as a source and in a folder",
];

fn exported() -> &'static [Value] {
    static EXPORT: OnceLock<Value> = OnceLock::new();
    EXPORT.get_or_init(|| export("transcripts/transcripts.json"))["transcripts"]
        .as_array()
        .expect("transcripts")
}

fn lines(value: &Value) -> Vec<String> {
    value
        .as_array()
        .expect("lines")
        .iter()
        .map(|line| line.as_str().expect("a line").to_string())
        .collect()
}

/// Runs [scenario] concise and verbose, each with fresh state, and compares each transcript with Kotlin's for [name].
fn transcripts(name: &str, scenario: impl Fn(bool) -> ProcessorRun) {
    assert!(PORTED.contains(&name), "'{name}' is missing from PORTED");
    let expected = exported()
        .iter()
        .find(|transcript| transcript["name"].as_str() == Some(name))
        .unwrap_or_else(|| panic!("no transcript '{name}' in the export"));
    let mismatches: Vec<String> = ["concise", "verbose"]
        .into_iter()
        .filter_map(|mode| {
            let expected = lines(&expected[mode]);
            let actual = scenario(mode == "verbose").transcript();
            (expected != actual).then(|| {
                format!(
                    "{mode}, expected (Kotlin):\n{}\n\n{mode}, actual (Rust):\n{}",
                    expected.join("\n"),
                    actual.join("\n")
                )
            })
        })
        .collect();
    assert!(
        mismatches.is_empty(),
        "Transcripts of '{name}' differ.\n\n{}",
        mismatches.join("\n\n")
    );
}

fn tmdb(fake: FakeTmdb) -> Box<SharedTmdb> {
    Box::new(SharedTmdb(Rc::new(fake)))
}

fn organizer(strategy: NamingStrategy) -> RecordingOrganizer {
    RecordingOrganizer::real(strategy)
}

/// A run with the real Jellyfin organizer.
fn options(verbose: bool) -> Options {
    Options {
        verbose,
        organizer: organizer(NamingStrategy::Jellyfin),
        ..Options::default()
    }
}

fn results(title: &str, found: Vec<MediaSearchResult>) -> (String, Vec<MediaSearchResult>) {
    (title.to_string(), found)
}

fn ghosts_2019() -> MediaSearchResult {
    show_result("Ghosts", Some("2019"), "1")
}

fn ghosts_2021() -> MediaSearchResult {
    show_result_with(
        "Ghosts",
        Some("2021"),
        "2",
        ShowExtras {
            match_confidence: 90.0,
            ..ShowExtras::default()
        },
    )
}

/// Ghosts (2021) with season 4 of 8 episodes.
fn ghosts_2021_tmdb() -> FakeTmdb {
    FakeTmdb::new(vec![ghosts_2021()]).with_seasons("2", vec![(4, 1..=8)])
}

// Demon Slayer as TMDB has it: each arc its own season, the arcs' romaji titles tagged with their season.
fn demon_slayer() -> MediaSearchResult {
    show_result_with(
        "Demon Slayer: Kimetsu no Yaiba",
        Some("2019"),
        "85937",
        ShowExtras {
            alternative_titles: &[
                "Kimetsu no Yaiba",
                "Kimetsu no Yaiba: Yuukaku-hen",
                "Kimetsu no Yaiba: Hashira Geiko-hen",
            ],
            season_titles: &[
                ("Kimetsu no Yaiba: Yuukaku-hen", 3),
                ("Kimetsu no Yaiba: Hashira Geiko-hen", 5),
            ],
            ..ShowExtras::default()
        },
    )
}

/// Removes a folder with everything in it when dropped, as Kotlin's `finally` does.
struct RemoveOnDrop(PathBuf);

impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Processes these [sources] (paths under a fresh temporary folder, shown as `<source>`) one by one, as the CLI does
/// the paths it is given, with a provider that finds nothing. [set_up] makes what they name in that folder.
fn process_sources(verbose: bool, sources: &[&str], set_up: impl FnOnce(&Path)) -> ProcessorRun {
    let organizer = organizer(NamingStrategy::Jellyfin);
    let recorded = Rc::clone(&organizer.recorded);
    let mut processor = processor::processor(
        tmdb(FakeTmdb::new(Vec::new())),
        NamingStrategy::Jellyfin,
        Box::new(organizer),
        Overrides::default(),
    );
    let root = temporary_root("plexify-sources-test");
    let library = join(&root, "library");
    fs::create_dir_all(&root).expect("the source folder");
    let lines = {
        let _remove = RemoveOnDrop(root.clone());
        set_up(&root);
        let (log, lines) = captured(verbose);
        for source in sources {
            processor.process(
                &log,
                &join(&root, source),
                &library,
                OperationMode::Hardlink,
                true,
            );
        }
        lines
    };
    let library_text = library.to_string_lossy().into_owned();
    let root_text = root.to_string_lossy().into_owned();
    let output = lines
        .borrow()
        .iter()
        .map(|line| {
            line.replace(&library_text, "<library>")
                .replace(&root_text, "<source>")
        })
        .collect();
    ProcessorRun {
        stats: processor.stats(),
        output,
        recorded,
        source: root,
    }
}

fn touch(file: &Path) {
    fs::write(file, "").expect("the file");
}

#[test]
fn every_exported_transcript_is_ported() {
    let names: BTreeSet<&str> = exported()
        .iter()
        .map(|transcript| transcript["name"].as_str().expect("a name"))
        .collect();
    let ported: BTreeSet<&str> = PORTED.into_iter().collect();
    assert_eq!(ported.len(), PORTED.len(), "a name is listed twice");
    let unported: Vec<_> = names.difference(&ported).collect();
    let unknown: Vec<_> = ported.difference(&names).collect();
    assert!(
        unported.is_empty() && unknown.is_empty(),
        "not ported: {unported:?}; not in the export: {unknown:?}"
    );
}

#[test]
fn a_movie_found_by_search() {
    transcripts("a movie found by search", |verbose| {
        let fake = FakeTmdb::new(vec![
            movie_result("Inception", Some("2010"), "27205"),
            movie_result_with("Inception: The Cobol Job", Some("2010"), "64956", 60.0, &[]),
        ]);
        run_processor(
            tmdb(fake),
            &["Inception.2010.1080p.BluRay.x264-SPARKS.mkv"],
            options(verbose),
        )
    });
}

#[test]
fn a_show_found_by_the_id_in_its_folder() {
    transcripts("a show found by the ID in its folder", |verbose| {
        let fake = FakeTmdb::new(vec![
            show_result_with(
                ".hack",
                Some("2002"),
                "8864",
                ShowExtras {
                    match_confidence: 80.0,
                    ..ShowExtras::default()
                },
            ),
            show_result("Hack", Some("2002"), "10457"),
        ])
        .with_seasons("8864", vec![(1, 1..=28)]);
        run_processor(
            tmdb(fake),
            &[
                "hack (2002) [tmdbid-8864]/Season 01/hack (2002) - S01E01 - Role Play.mkv",
                "hack (2002) [tmdbid-8864]/Season 01/hack (2002) - S01E02 - Guardian.mkv",
            ],
            options(verbose),
        )
    });
}

#[test]
fn an_id_in_the_path_naming_another_movie_gives_way_to_the_title() {
    transcripts(
        "an ID in the path naming another movie gives way to the title",
        |verbose| {
            let fake = FakeTmdb::new(vec![
                movie_result("Hamlet", Some("1996"), "10549"),
                movie_result("Hamlet", Some("1990"), "10264"),
            ]);
            run_processor(
                tmdb(fake),
                &["Hamlet (1990) [tmdbid-10549]/Hamlet (1990) [tmdbid-10549].mkv"],
                options(verbose),
            )
        },
    );
}

#[test]
fn movies_by_the_id_in_their_path_or_by_a_title_that_matches_nothing_confidently() {
    transcripts(
        "movies by the ID in their path or by a title that matches nothing confidently",
        |verbose| {
            let fake = FakeTmdb {
                id_records: vec![movie_result("Dune: Part Two", Some("2024"), "693134")],
                results_by_title: vec![
                    results(
                        "arrival",
                        vec![movie_result("Arrival", Some("2016"), "329865")],
                    ),
                    results(
                        "solaris",
                        vec![movie_result_with(
                            "Solar Attack",
                            Some("2006"),
                            "1",
                            0.0,
                            &[],
                        )],
                    ),
                    results(
                        "ponyo",
                        vec![movie_result("My Neighbor Totoro", Some("1988"), "8392")],
                    ),
                ],
                ..FakeTmdb::default()
            };
            run_processor(
                tmdb(fake),
                &[
                    "Dune Part Two (2024) [tmdbid-693134]/Dune Part Two (2024) [tmdbid-693134].mkv",
                    // TMDB has no movie 999: the ID gives way to the title.
                    "Arrival (2016) [tmdbid-999]/Arrival (2016) [tmdbid-999].mkv",
                    "Solaris.1080p.mkv",
                    "Ponyo.1080p.mkv",
                ],
                options(verbose),
            )
        },
    );
}

#[test]
fn a_runner_up_show_takes_a_season_the_best_match_lacks() {
    transcripts(
        "a runner-up show takes a season the best match lacks",
        |verbose| {
            let fake = FakeTmdb::new(vec![ghosts_2019(), ghosts_2021()])
                .with_seasons("1", vec![(1, 1..=6)])
                .with_seasons("2", vec![(4, 1..=8)]);
            run_processor(
                tmdb(fake),
                &["Ghosts.S04E01.1080p.WEB.mkv", "Ghosts.S04E02.1080p.WEB.mkv"],
                options(verbose),
            )
        },
    );
}

#[test]
fn an_episode_group_maps_a_cour_onto_the_providers_season() {
    transcripts(
        "an episode group maps a cour onto the provider's season",
        |verbose| {
            // The provider keeps one 24-episode season; its "Cours" group splits it in two, as the release does.
            let cours = |show: &CanonicalShow| {
                let episodes: Vec<CanonicalEpisode> = (1..=24)
                    .map(|episode| CanonicalEpisode {
                        show: show.clone(),
                        season: 1,
                        episode,
                        title: format!("Episode {episode}"),
                        last_episode: None,
                    })
                    .collect();
                vec![EpisodeGroup {
                    name: "Cours".to_string(),
                    kind: EpisodeGroupType::Tv,
                    parts: vec![
                        EpisodeGroupPart {
                            name: "Cour 1".to_string(),
                            order: 1,
                            episodes: episodes[..12].to_vec(),
                        },
                        EpisodeGroupPart {
                            name: "Cour 2".to_string(),
                            order: 2,
                            episodes: episodes[12..].to_vec(),
                        },
                    ],
                }]
            };
            let fake = FakeTmdb {
                episode_groups_of: Box::new(cours),
                ..FakeTmdb::new(vec![show_result("Gate", Some("2015"), "62745")])
            }
            .with_seasons("62745", vec![(1, 1..=24)]);
            run_processor(
                tmdb(fake),
                &["Gate - S02E01.mkv", "Gate - S02E02.mkv"],
                options(verbose),
            )
        },
    );
}

#[test]
fn an_arc_title_names_the_season() {
    transcripts("an arc title names the season", |verbose| {
        let fake = FakeTmdb::new(vec![demon_slayer()])
            .with_seasons("85937", vec![(1, 1..=26), (3, 1..=11), (5, 1..=8)]);
        run_processor(
            tmdb(fake),
            &[
                "Kimetsu_no_Yaiba_-_Hashira_Geiko-hen_[01]_[AniLibria]_[WEBRip_1080p_HEVC].mkv",
                "Kimetsu_no_Yaiba_-_Hashira_Geiko-hen_[08]_[AniLibria]_[WEBRip_1080p_HEVC].mkv",
                "Kimetsu_no_Yaiba_-_Yuukaku-hen_[01]_[AniLibria_TV]_[WEBRip_1080p_HEVC].mkv",
            ],
            options(verbose),
        )
    });
}

#[test]
fn an_arc_no_season_title_places_is_skipped() {
    transcripts("an arc no season title places is skipped", |verbose| {
        // Demon Slayer without the arcs' titles.
        let untagged = show_result_with(
            "Demon Slayer: Kimetsu no Yaiba",
            Some("2019"),
            "85937",
            ShowExtras {
                alternative_titles: &["Kimetsu no Yaiba"],
                ..ShowExtras::default()
            },
        );
        let fake =
            FakeTmdb::new(vec![untagged]).with_seasons("85937", vec![(1, 1..=26), (3, 1..=11)]);
        run_processor(
            tmdb(fake),
            &["Kimetsu_no_Yaiba_-_Yuukaku-hen_[10]_[AniLibria_TV]_[WEBRip_1080p_HEVC].mkv"],
            options(verbose),
        )
    });
}

#[test]
fn a_number_closing_the_title_is_the_season() {
    transcripts("a number closing the title is the season", |verbose| {
        let fake = FakeTmdb {
            results_by_title: vec![results(
                "devil may cry",
                vec![show_result("Devil May Cry", Some("2025"), "235930")],
            )],
            ..FakeTmdb::default()
        }
        .with_seasons("235930", vec![(1, 1..=8), (2, 1..=8)]);
        run_processor(
            tmdb(fake),
            &[
                "Devil_May_Cry_2_[01]_[HEVC].mkv",
                "Devil_May_Cry_2_[08]_[HEVC].mkv",
            ],
            options(verbose),
        )
    });
}

#[test]
fn a_film_missing_from_the_first_results_is_found_with_the_year() {
    transcripts(
        "a film missing from the first results is found with the year",
        |verbose| {
            let fake = FakeTmdb {
                movies_by_year: vec![results(
                    "1974",
                    vec![
                        movie_result_with("Countess Dracula", Some("1971"), "39043", 50.0, &[]),
                        movie_result("Dracula", Some("1974"), "86889"),
                    ],
                )],
                ..FakeTmdb::new(vec![
                    movie_result("Dracula", Some("1931"), "138"),
                    movie_result("Dracula", Some("2025"), "1246049"),
                ])
            };
            run_processor(
                tmdb(fake),
                &["Dracula.1974.1080p.BluRay.mkv"],
                options(verbose),
            )
        },
    );
}

#[test]
fn a_year_closing_a_movie_name_is_read_as_part_of_its_title() {
    transcripts(
        "a year closing a movie name is read as part of its title",
        |verbose| {
            let fake = FakeTmdb {
                results_by_title: vec![results(
                    "wonder woman 1984",
                    vec![movie_result("Wonder Woman 1984", Some("2020"), "464052")],
                )],
                ..FakeTmdb::new(vec![movie_result("Wonder Woman", Some("2017"), "297762")])
            };
            run_processor(
                tmdb(fake),
                &["Wonder.Woman.1984.1080p.WEBRip.mkv"],
                options(verbose),
            )
        },
    );
}

#[test]
fn a_season_that_fails_to_load_fails_the_file() {
    transcripts("a season that fails to load fails the file", |verbose| {
        // The first fetch fails; the second file's fetch loads it.
        let fake = FakeTmdb {
            failing_seasons: vec!["2:4".to_string()],
            season_failures: 1,
            ..ghosts_2021_tmdb()
        };
        run_processor(
            tmdb(fake),
            &["Ghosts.S04E01.1080p.WEB.mkv", "Ghosts.S04E02.1080p.WEB.mkv"],
            options(verbose),
        )
    });
}

#[test]
fn an_imdb_lookup_that_fails_fails_the_file() {
    transcripts("an IMDb lookup that fails fails the file", |verbose| {
        // The Plex template tags folders with the IMDb ID. The first lookup fails; the second file's loads it.
        let fake = FakeTmdb {
            failing_external_ids: vec!["2".to_string()],
            external_id_failures: 1,
            ..ghosts_2021_tmdb()
        };
        run_processor(
            tmdb(fake),
            &["Ghosts.S04E01.1080p.WEB.mkv", "Ghosts.S04E02.1080p.WEB.mkv"],
            Options {
                naming_strategy: NamingStrategy::Plex,
                verbose,
                organizer: organizer(NamingStrategy::Plex),
                ..Options::default()
            },
        )
    });
}

#[test]
fn a_search_that_fails_fails_the_file() {
    transcripts("a search that fails fails the file", |verbose| {
        // The first search finds no Dracula from 1974, and the search with the year times out.
        let fake = FakeTmdb {
            year_search_failure: Some(MetadataError::new(
                ErrorKind::Timeout,
                "TMDB request timed out searching movies",
            )),
            ..FakeTmdb::new(vec![movie_result("Dracula", Some("1931"), "138")])
        };
        run_processor(
            tmdb(fake),
            &["Dracula.1974.1080p.BluRay.mkv"],
            options(verbose),
        )
    });
}

#[test]
fn a_second_file_for_a_target_taken_in_this_run_is_skipped() {
    transcripts(
        "a second file for a target taken in this run is skipped",
        |verbose| {
            run_processor(
                tmdb(ghosts_2021_tmdb()),
                &["Ghosts - S04E01.mkv", "Ghosts.S04E01.mkv"],
                options(verbose),
            )
        },
    );
}

#[test]
fn a_file_whose_target_holds_another_file_is_skipped() {
    transcripts(
        "a file whose target holds another file is skipped",
        |verbose| {
            // A run into an existing library: the library (under the source folder here) already has the episode.
            run_processor(
                tmdb(ghosts_2021_tmdb()),
                &[
                    "Ghosts.S04E01.mkv",
                    "library/Ghosts (2021) [tmdbid-2]/Season 04/Ghosts (2021) - S04E01 - Episode 1.mkv",
                ],
                options(verbose),
            )
        },
    );
}

#[test]
fn files_already_in_their_place_in_the_library_are_left_there() {
    transcripts(
        "files already in their place in the library are left there",
        |verbose| {
            // Plexify run over its own library: each file's target is the file itself.
            run_processor(
                tmdb(ghosts_2021_tmdb()),
                &[
                    "Ghosts (2021) [tmdbid-2]/Season 04/Ghosts (2021) - S04E01 - Episode 1.mkv",
                    "Ghosts (2021) [tmdbid-2]/Season 04/Ghosts (2021) - S04E02 - Episode 2.mkv",
                ],
                Options {
                    dir_name: Some("library".to_string()),
                    ..options(verbose)
                },
            )
        },
    );
}

#[test]
fn a_title_no_reading_of_its_year_matches_is_reported_after_the_last_search() {
    transcripts(
        "a title no reading of its year matches is reported after the last search",
        |verbose| {
            // Neither the search with the year nor the year read as part of the title finds a match.
            let space_2001 = show_result("Space", Some("2001"), "1");
            let fake = FakeTmdb {
                results_by_title: vec![
                    results("space", vec![space_2001.clone()]),
                    results("space 1999", vec![space_2001]),
                ],
                ..FakeTmdb::new(vec![movie_result("Dracula", Some("1931"), "138")])
            };
            run_processor(
                tmdb(fake),
                &["Dracula.1974.1080p.mkv", "Space.1999.S01E01.mkv"],
                options(verbose),
            )
        },
    );
}

#[test]
fn a_movie_the_year_set_by_the_user_rules_out_is_reported_after_the_search_with_the_year() {
    transcripts(
        "a movie the year set by the user rules out is reported after the search with the year",
        |verbose| {
            let fake = FakeTmdb::new(vec![movie_result("Dracula", Some("1931"), "138")]);
            run_processor(
                tmdb(fake),
                &["Dracula.1080p.mkv"],
                Options {
                    overrides: Overrides {
                        year: Some("1974".to_string()),
                        ..Overrides::default()
                    },
                    ..options(verbose)
                },
            )
        },
    );
}

#[test]
fn files_with_no_match_are_skipped() {
    transcripts("files with no match are skipped", |verbose| {
        let fake = FakeTmdb {
            results_by_title: vec![
                results("xqzv", Vec::new()),
                results("unknown show", Vec::new()),
            ],
            ..FakeTmdb::new(vec![ghosts_2021()])
        }
        .with_seasons("2", vec![(1, 1..=6), (4, 1..=8)]);
        run_processor(
            tmdb(fake),
            &[
                "Xqzv.1080p.mkv",
                "Unknown.Show.S01E01.mkv",
                "Ghosts.S04E12.1080p.WEB.mkv",
                "Ghosts_[03]_[1080p].mkv",
                "Ghosts.S04E08-E09.1080p.WEB.mkv",
                "notes.txt",
            ],
            options(verbose),
        )
    });
}

#[test]
fn with_overwrite_a_file_replaces_another_at_its_target() {
    transcripts(
        "with overwrite a file replaces another at its target",
        |verbose| {
            // As in the run into an existing library above, now with overwrite: the library's own file is still left
            // in place.
            let overwriting = RecordingOrganizer::with(Box::new(DefaultFileOrganizer::new(
                NamingStrategy::Jellyfin,
                true,
                Box::new(PlatformFileSystem),
            )));
            run_processor(
                tmdb(ghosts_2021_tmdb()),
                &[
                    "Ghosts.S04E01.mkv",
                    "library/Ghosts (2021) [tmdbid-2]/Season 04/Ghosts (2021) - S04E01 - Episode 1.mkv",
                ],
                Options {
                    verbose,
                    organizer: overwriting,
                    ..Options::default()
                },
            )
        },
    );
}

/// An organizer that fails on every file.
struct FailingOrganizer;

impl FileOrganizer for FailingOrganizer {
    fn organize(
        &mut self,
        _source: &Path,
        _destination_root: &Path,
        _media: &LibraryMedia,
        _parsed: &ParsedMediaInfo,
        _mode: OperationMode,
        _is_test_mode: bool,
    ) -> io::Result<OrganizeOutcome> {
        Err(io::Error::other("Access is denied"))
    }
}

#[test]
fn a_file_the_organizer_fails_on_fails() {
    transcripts("a file the organizer fails on fails", |verbose| {
        let fake = FakeTmdb::new(vec![movie_result("Inception", Some("2010"), "27205")]);
        run_processor(
            tmdb(fake),
            &["Inception.2010.1080p.BluRay.x264-SPARKS.mkv"],
            Options {
                verbose,
                organizer: RecordingOrganizer::with(Box::new(FailingOrganizer)),
                ..Options::default()
            },
        )
    });
}

#[test]
fn source_paths_that_are_missing_or_hold_no_media() {
    transcripts(
        "source paths that are missing or hold no media",
        |verbose| {
            process_sources(
                verbose,
                &[
                    "missing/Movie (2020).mkv",
                    "notes.txt",
                    "empty",
                    "Xqzv.1080p.mkv",
                ],
                |root| {
                    touch(&join(root, "notes.txt"));
                    touch(&join(root, "Xqzv.1080p.mkv"));
                    fs::create_dir_all(join(root, "empty")).expect("the folder");
                },
            )
        },
    );
}

#[test]
fn a_broken_symlink_fails_as_a_source_and_in_a_folder() {
    // Skipped where this system doesn't allow creating symlinks.
    let probe = files::TempRoot::new("plexify-link-probe");
    if files::symlink(&probe.path().join("probe"), "missing").is_none() {
        return;
    }
    let link = |at: &Path| {
        files::symlink(at, "missing.mkv").expect("symlinks are allowed");
    };
    transcripts(
        "a broken symlink fails as a source and in a folder",
        |verbose| {
            process_sources(verbose, &["Broken.mkv", "folder", "only-broken"], |root| {
                link(&join(root, "Broken.mkv"));
                fs::create_dir_all(join(root, "folder")).expect("the folder");
                link(&join(&join(root, "folder"), "Gone.mkv"));
                touch(&join(&join(root, "folder"), "Xqzv.1080p.mkv"));
                fs::create_dir_all(join(root, "only-broken")).expect("the folder");
                link(&join(&join(root, "only-broken"), "Gone.mkv"));
            })
        },
    );
}
