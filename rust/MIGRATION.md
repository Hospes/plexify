# Rust migration plan

Plexify is being rewritten from Kotlin/Native to Rust. This file holds the rules, the decisions and the progress. Every Rust PR follows it and updates its checklist.

The setup of the Rust tools is in [SETUP.md](SETUP.md).

## Goal

A Rust binary that behaves exactly like the Kotlin one: the same parse results, the same TMDB requests, the same library paths, the same printed output. Then it replaces the Kotlin binary in releases.

Why: smaller binaries, Tier 1 build targets on Windows and Linux (Kotlin's `mingwX64` is Tier 3), no JVM or Gradle, and no Win32 workaround code. Kotlin/Native was never a speed problem: Plexify waits for TMDB, not for the CPU.

## Rules

1. **Identical behavior is the only rule.** The Rust code may be structured differently from the Kotlin code. Copying a Kotlin file closely is fine where it makes a port easier to check, but it is not required.
2. **Kotlin is the reference, and it is frozen.** No features and no fixes go to `main` during the migration. When Kotlin and Rust disagree, Kotlin is right.
3. **Bugs are ported as they are.** A Kotlin bug found during the port is copied into Rust and written down under [Kotlin bugs found](#kotlin-bugs-found). It is fixed after the switch. A port that also changes behavior can't be checked against Kotlin.
4. **Every step passes its parity gate before it merges.** The gates are listed with each phase.
5. **The differences we accept are listed below.** Anything not on that list must match exactly.

### Accepted differences

| What | Why |
|---|---|
| The `--help` layout | Clikt and clap lay out help differently. The option names, defaults and the TMDB attribution must still match. |
| The wording of network errors (connection, TLS, DNS) | Kotlin prints curl's reason. Rust's HTTP client has its own messages. The kind of failure and how the file is counted must still match. |

## Branches and PRs

- `main` stays Kotlin-only until the switch.
- `rust/main` is the integration branch. It starts at the `main` commit the migration began from.
- Each step, feature or fix gets its own branch from `rust/main`, named `rust/<topic>` (for example `rust/phase-1-parser`), and a PR into `rust/main`. The PR is merged with rebase, like on `main`.
- At the switch, one PR merges `rust/main` into `main`.
- Commits follow the Conventional Commits rules in CLAUDE.md. Porting existing behavior is `refactor` (no behavior change). Tests are `test`, CI is `ci`, and dependencies and project setup are `build`. The release notes of the first Rust release are written by hand (see Phase 7).

## Shared test data

Rust tests check against the same data as the Kotlin tests:

- **Source of truth:** the existing Kotlin tests. On `rust/main`, small Kotlin tests export their cases to `testdata/` at the repository root (JSON or plain text). Each export test fails when the committed file differs from what Kotlin produces now. This adds test code on `rust/main` only: the Kotlin app code stays unchanged.
- **Rust tests** read `testdata/` and must pass every case.
- Kotlin is frozen, so each export is written once, before its phase starts.

Exported sets:

- parser cases (movie, episode, path IDs, release groups)
- naming cases (`PathFormatterTest`)
- ranking and scoring cases (`MatchRankerTest`, `MatchScoringTest`, `TitleSimilarityTest`, `EpisodeGroupMapperTest`)
- the corpus: the recorded TMDB of `CorpusTmdb.kt` as request → response pairs, and the expected `CorpusTest` blocks
- the transcripts of `TranscriptTest` (concise and verbose)
- a long list of real filenames for differential runs (the corpus names plus a listing of a real library)

## Known traps

- **Regex character classes.** In Kotlin, `\d`, `\w` and `\b` match ASCII only. In Rust's `regex` crate they match all of Unicode by default. Plexify uses them about 60 times and sees Cyrillic and Japanese release names. Rust must use ASCII mode for them (`(?-u:\w)`, or `[0-9]` for `\d`), and the tests must include non-Latin names.
- **Lookarounds.** 8 of the 49 regexes use lookahead or lookbehind. Rust's `regex` crate has none, so those need `fancy-regex`, or a rewrite proven equal by the parser cases.
- **String length.** Kotlin strings count UTF-16 units, Rust strings count UTF-8 bytes. About 80 places use `length`, `take`, `substring` and similar.
- **Printed text.** The transcripts print Kotlin's own formats, for example `Movie(title=Inception, year=2010, imdbId=null, tmdbId=27205)`. Rust must print exactly that, with a hand-written `Display`, not `Debug`.
- **Numbers.** Scores print as `25.00`. Rounding of halves must match Kotlin's.
- **Sorting.** `FileNameOrder` (case-insensitive, numbers by value) decides which file wins a target. Rust must sort exactly the same, including ties.

## Technical choices (proposed)

| Need | Kotlin today | Rust (proposed) |
|---|---|---|
| CLI | Clikt | `clap` (derive) |
| JSON | kotlinx.serialization | `serde`, `serde_json` |
| Regex | Kotlin `Regex` | `regex`, plus `fancy-regex` for lookarounds |
| HTTP | Ktor + curl, coroutines | a blocking client (`ureq` is the candidate), no async runtime: files are processed one at a time |
| HTTPS certificates | Schannel on Windows, the distro's CA bundle on Linux | the system's certificate store, as today (check the client's support in Phase 3) |
| Files | kotlinx-io + Win32 wrappers in C | `std::fs` (handles Windows long paths for absolute paths), plus a small crate or `windows-sys` for file identity |
| Built-in TMDB key, version | `buildconfig` plugin, `git describe` in Gradle | a `build.rs` script that reads the same sources |

Each choice is confirmed when its phase starts, against the crate's own docs.

## Phases

### Phase 0: groundwork

- [x] Create the Cargo project in `rust/` (`cargo init rust --name plexify`, because the folder already holds this plan)
- [x] Ignore `rust/target/` in the root `.gitignore`
- [x] Pin the Rust version in `rust/rust-toolchain.toml` (1.100, with `rustfmt` and `clippy`)
- [x] Commit `rust/Cargo.lock`
- [x] Add CI jobs for Rust on Linux and Windows: `cargo fmt --check`, `cargo clippy` (warnings fail the job), `cargo test`. They run on PRs into `rust/main` and on pushes to it.
- [x] Add a Rust section to CLAUDE.md on `rust/main`: commands, and a pointer to this plan
- [ ] Repository settings (maintainer): add `rust/main` to a ruleset that requires a PR and the checks `Rust (Linux)` and `Rust (Windows)`

**Gate:** the empty project builds, and CI passes on both systems.

### Phase 1: parsing

`ParsedMediaInfo` and the other models, `ReleaseTags`, `MediaFilenameParser` with the episode and movie parsers, `ReleaseGroupReader`, `PathIdReader`.

- [ ] Export the parser cases to `testdata/`
- [ ] Port the parsing code
- [ ] Differential run: both versions parse the real-filename list, and the outputs are compared

**Gate:** every exported case passes, and the differential run shows no differences.

### Phase 2: naming and ranking

`NamingStrategy`, `PathFormatter`, `TitleSimilarity`, `MatchScoring`, `MatchRanker`, `EpisodeGroupMapper`.

- [ ] Export the naming, ranking and scoring cases
- [ ] Port the code

**Gate:** every exported case passes, with the same scores to the last printed digit.

### Phase 3: TMDB client

The DTOs, `TmdbCredentials`, `TmdbHttp` (timeouts, retries on 429, the unreachable counter, URL redaction), `TmdbProvider`, `TmdbMappers`, `MetadataService`. HTTP goes through a small trait, so tests use a fake server, as `MockEngine` does in Kotlin.

- [ ] Pick the HTTP client and check its certificate-store support
- [ ] Port the code
- [ ] Port the `Tmdb*Test` scenarios (timeouts, 429, 404, unreadable bodies, cancellation, redaction)

**Gate:** the ported scenarios pass, and the requests match Kotlin's for the corpus (`RequestBudgetTest`).

### Phase 4: pipeline

`MetadataCache`, `MetadataRepository`, `MatchSearch`, `MovieMatcher`, `ShowMatcher`, `EpisodeResolver`, `MediaProcessor`, `FileOutcome`, logging.

- [ ] Export the corpus (recorded TMDB and expected blocks) and the transcripts
- [ ] Port the code
- [ ] Port the processor scenarios (`IdLookupTest`, `EpisodeFallbackTest`, `MetadataRepositoryCacheTest` and the other `core` tests)

**Gate:** the corpus blocks and all transcripts match character for character.

### Phase 5: files

`FileSystemUtils`, `walkFiles` with `FileNameOrder`, `DefaultFileOrganizer` (hardlink, move, overwrite, claimed targets, same-volume check), Windows long paths and symlinks.

- [ ] Port the code
- [ ] Port `DefaultFileOrganizerTest`, `FileSystemUtilsTest` and the platform tests

**Gate:** the tests pass on Linux and Windows CI.

### Phase 6: CLI

`App`: the options with the same names and defaults, the credential check, `--test`, `--version`, the TMDB attribution, the built-in key.

- [ ] Port the code
- [ ] Side-by-side run: both binaries run with `--test` on a real library at the same moment, and the outputs are compared (only the accepted differences may remain)
- [ ] The maintainer checks the matches on real releases

**Gate:** the side-by-side run and the maintainer's check.

### Phase 7: switch

- [ ] Release workflow builds the Rust binaries (Linux x64, Linux arm64 on a native arm64 runner, Windows x64), with the version from `git describe`
- [ ] Decide: static Linux binary (musl) or glibc as today
- [ ] Compare the binary sizes with the last Kotlin release
- [ ] Merge `rust/main` into `main`, and release with a "What changes for users" note (help layout, error wording). Write the release notes by hand: the port's many `refactor` commits say nothing to users.
- [ ] Separate PR: remove the Kotlin code, Gradle and its CI, and update README and CLAUDE.md

## Decisions

| Date | Decision |
|---|---|
| 2026-12-18 | Rewrite in Rust, in this repository, under `rust/`. |
| 2026-12-18 | Identical behavior is the only rule; the structure may differ. |
| 2026-12-18 | `rust/main` is the integration branch; step PRs go into it; it merges into `main` at the switch. |
| 2026-12-18 | Kotlin is fully frozen during the migration. |
| 2026-12-18 | Accepted differences: `--help` layout and network error wording (proposed). |
| 2026-12-18 | HTTPS uses the system's certificate store, as today (proposed). |

## Kotlin bugs found

Bugs found during the port. Each is ported as it is and fixed after the switch.

(none yet)
