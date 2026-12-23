# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

Plexify is a cross-platform command-line tool written in Rust. It organizes movie and TV show files into a clean library structure for media servers (Plex, Jellyfin). It is released for Linux x64 and arm64 (static musl binaries) and Windows x64. One crate: the program is the library in `src/lib.rs` with a small `src/main.rs`.

Until 0.6.8 Plexify was written in Kotlin/Native. The port promised the same matches and the same library paths, so existing libraries stay whole: the tests in `tests/*_parity.rs` compare with what 0.6.8 did ([testdata/README.md](testdata/README.md)). [docs/rust-migration.md](docs/rust-migration.md) is the record of the port: the differences a user may notice, the decisions, and the **bugs of the Kotlin version that were ported as they are and are still to fix**.

## Commands

```bash
cargo build                        # debug build -> target/debug/plexify(.exe)
cargo build --release              # -> target/release/plexify(.exe)
cargo test                         # all tests
cargo test <part of a test name>   # some of them
cargo clippy --all-targets         # lints
cargo fmt                          # format
```

`rust-toolchain.toml` pins the Rust version; rustup installs it on the first build. [docs/setup.md](docs/setup.md) has the setup for each system and the static Linux build. CI fails on a lint warning, on code `cargo fmt` would change, and on a failing test.

`tests/transcripts.rs` pins everything the processor prints (concise and verbose) for representative scenarios, against `testdata/transcripts/transcripts.json`. After an intended output change, copy the new lines from the failure message into that file, and check the diff before committing. The other recorded results in `testdata/` work the same way: a deliberate change of behavior edits the cases it changes, one by one, with the reason in the PR.

### Verifying a change end to end

Unit tests don't touch the network, and several bugs (alias matching, 404 season bodies, year scoring) only showed up against live TMDB. For anything in the parse → search → organize path, also run the binary as a dry run on real filenames, with the key from `local.properties` built in:

```bash
cargo run -- --test <source-dir> <scratch-dest-dir>
```

`--test` touches no files. Report the matched titles to the maintainer, who checks the result against real releases before a change is committed.

### Workflow

- `main` is protected by two repo rulesets: changes land only through a pull request, and the `Build & test (Linux)`, `Build & test (Linux arm64)` and `Build & test (Windows)` checks must pass. Work on a branch and open a PR; the maintainer reviews and merges.
- `main – review` requires no approval: the maintainer is the only one with write access, so nothing merges without them, and GitHub doesn't let authors approve their own PRs. [.github/CODEOWNERS](.github/CODEOWNERS) still requests the maintainer's review on other people's PRs. If collaborators get write access, set required approvals to 1 with code owner review. `main – safety` (CI) has no bypass.
- Merge into `main` with **rebase** (history is linear, no merge commits; the `main` ruleset allows nothing else, and the repository allows only rebase and squash); head branches are deleted automatically after merge.
- Release by pushing a tag on `main` once CI is green there (see below); never publish a GitHub Release by hand.

### API keys

Metadata providers need keys, resolved at **build time** by [build.rs](build.rs) in priority order: environment variables > `local.properties` (untracked, in the repository root). Keys: `TMDB_API_KEY`, `TMDB_API_ACCESS_TOKEN` (either one is enough for TMDB; the token is preferred). They are baked into the binary (`app::Build`). Cargo doesn't notice a `local.properties` created after the last build: run `touch build.rs` once.

At **runtime**, `TmdbCredentials::resolve` (`data/tmdb/credentials.rs`) picks the user's own credentials (`--tmdb-access-token`/`--tmdb-api-key` or the `TMDB_API_ACCESS_TOKEN`/`TMDB_API_KEY` env vars) as a set, and falls back to the built-in values only when the user gave none — never a mix. Release binaries get the built-in key from the `TMDB_API_ACCESS_TOKEN`/`TMDB_API_KEY` repo secrets; it is shared by every user and extractable, so TMDB may revoke it. `app::run` checks the credentials once per run (`TmdbProvider::verify_credentials`) and fails with instructions on HTTP 401, distinguishing user vs built-in credentials. The TMDB terms (section 3) require the attribution notice `TMDB_ATTRIBUTION`, shown in the `--help` epilog and the README (with the TMDB logo) — keep it. `--version` prints only the version.

### Versioning & releases

The version is derived from `git describe --tags` plus a branch-based suffix (`release/*` → `-RC`, `feature/*` → `-FEATURE`), see [build.rs](build.rs); the version in `Cargo.toml` isn't used. A release is cut by pushing a semver tag (e.g. `0.2.1`, no `v` prefix) on `main`. [.github/workflows/release.yml](.github/workflows/release.yml) first runs a gate, [scripts/check-ci-passed.sh](scripts/check-ci-passed.sh), which fails the release unless the tagged commit is on `main` and the latest run of each required CI check concluded success on it (it waits up to 40 minutes for CI still running; after a failure, re-run the workflow once CI is green). Then it builds and packs the Linux x64/arm64 and Windows binaries (static musl on Linux, a static C runtime on Windows) and, in parallel, has Gemini CLI write the notes by following the `release-notes` skill. [scripts/validate-release-notes.sh](scripts/validate-release-notes.sh) checks those notes, and the GitHub Release is created last, with the binaries and the notes together. If notes generation or validation fails, the release still ships with GitHub's generated notes and a warning on the run; use the `release-notes` skill locally to rewrite them. Re-running the workflow uses the workflow files from the tagged commit, so a workflow fix needs the tag moved to a commit that has it.

CI ([.github/workflows/ci.yml](.github/workflows/ci.yml)) runs on every PR and push to `main`, on Linux x64, Linux arm64 and Windows: format, lints, tests (on Linux also as the static build), and the release build itself. Its job names are required status checks in the repo's `main – safety` ruleset, and the release gate waits for them: renaming a job means updating both. Two shared actions keep CI and the release the same: [setup-build](.github/actions/setup-build/action.yml) is the one place that says what is built on which runner, and [build-release](.github/actions/build-release/action.yml) builds, checks the version, packs and uploads. CI runs it on every PR without a TMDB key, so a problem with the release build shows before a tag; its archives can be downloaded from the run. Dependabot opens grouped monthly PRs for Cargo and Actions, and one for the pinned Rust version.

## Commit Convention (required)

Commits follow **Conventional Commits** — release notes are generated automatically from commit messages, so the format is mandatory:

```
<type>(<scope>)?: <summary>

[optional body]

[optional footer, e.g. BREAKING CHANGE: ...]
```

- **Types** (drive release-note sections and semver bumps):
  - `feat:` — new user-facing capability → minor bump
  - `fix:` — bug fix → patch bump
  - `perf:` — performance improvement → patch bump
  - `refactor:` — code change with no behavior change
  - `docs:`, `test:`, `build:`, `ci:`, `chore:` — excluded from release notes
- **Breaking changes**: append `!` after the type/scope (`feat!:` or `feat(cli)!:`) and/or add a `BREAKING CHANGE:` footer → major bump.
- **User-visible changes that aren't marked breaking** (renamed library folders or files, a removed or changed option): keep the type (`feat`/`fix`) and add a paragraph to the body that starts with `Existing libraries:` or `What changes for users:`, saying what changes, what the next run does, and what to do. The `release-notes` skill turns it into a ⚠️ Upgrade Notes entry. The 0.x releases use this instead of `!`, which would force 1.0.0.
- **Scopes** (optional, lowercase): `parser`, `metadata`, `naming`, `cli`, `core`, `cache`, `build`, `ci`, `deps` (dependency bumps, as Dependabot writes them: `build(deps): …`, `ci(deps): …`).
- Summary: imperative mood, lowercase after the colon, no trailing period, ≤ 72 chars.

Examples:

```
feat(parser): detect HDR and edition tags in filenames
fix(naming): strip trailing space when {version} placeholder is empty
feat(cli)!: rename --dry-run flag to --test
```

## Architecture

The processing pipeline (README "How It Works"): **Parse → Search → Consolidate → Format → Organize**. Understanding one file requires knowing where it sits in this flow:

1. **CLI entry**: `src/main.rs` hands the arguments to `cli::main` (`src/cli/mod.rs`, clap), which reads them into `app::Options`; `app::run` wires everything and calls `MediaProcessor::process` per source path.
2. **Parse**: `domain/parser` (pure, regex-tiered; `parser::parse` is the only entry point, over `episode` with the episode tiers, `movie` with the movie fallback, `release_group`, `path_id`, and `release_tags` with the tags, stop words and years they share) extracts title/year/season/episode/resolution/quality/HDR/edition from filenames into `ParsedMediaInfo::Movie` or `::Episode`. The parent directory name is used as a fallback for season detection. It also reads the movie or show ID the path names (`media_id`): an ID tag in the file name, its folder, or the show folder above an episode's season folder (a folder only when it names the file's own title), else Plexify's own ID-fallback title (`tmdb-1721501 (2026)`). `from_title` marks an ID whose name has such an ID for its title. A name that starts with a number in square brackets, then has a title and a year in round brackets (`[02] The Bourne Supremacy (2004)`), may be a movie of a collection or an episode: it is a `Movie` whose `as_episode` holds the episode it would be, and `with_overrides` takes that one when `-t`, `-s` or `--episode-offset` is set.
3. **Search**: `core/processor.rs` only orchestrates: `core/movie_matcher.rs` finds a movie file's movie and `core/show_matcher.rs` an episode file's candidate shows (after reading a number closing the title as its season when the show has that season), both through `core/match_search.rs`, which holds what they share (the search with its alias lookups, the printed ranking, `rank_by_id`, the year read as part of the title, and keeping a failed second search out once an earlier one found a candidate). When the path names an ID (and no `-t`/`-y` is set), the matcher looks it up directly (`find_movie`/`find_show`: TMDB `movie/{id}` or `tv/{id}`, one request that brings the alternative titles and the IMDb ID too (`append_to_response`), after `find/{imdb_id}` for an IMDb ID) instead of searching. The record must still pass the ranker for the parsed title and year, as a search result would (a `from_title` ID instead needs a record title Plexify names by its ID, `is_named_by_id`, and no contradicting year); otherwise, or when TMDB has no such record, the title is searched. Otherwise the title is searched through `domain/metadata_service.rs`, which queries the `MetadataProvider`s (`data/`) that `resolve_active_providers` picks: TMDB first, others only when the naming template uses an ID they supply (`NamingStrategy::required_metadata_fields`). `app` gives it only `TmdbProvider`.
    - **A numbered movie** (`as_episode` set) needs a sure match (`is_sure_match`): a similar title (`MIN_NUMBERED_MOVIE_SIMILARITY`), a year that fits, no ID in the path that names something else, and no show from the same search the name may mean (`may_mean`). Otherwise the file is skipped with a hint.
    - **Timeouts and retries**: every TMDB call has connect and request timeouts (`TmdbTimeouts`; files are processed sequentially, so a stall would block the run) and is retried on HTTP 429 and, once, on a timeout. A failure is a `MetadataError` whose `ErrorKind` tells them apart (`Timeout`, `Connection` with the client's reason, …), with a short message that never includes the URL. After `unreachable_after` (3) requests in a row with no answer (an alias lookup with no answer isn't counted: it has a shorter timeout, so a slow TMDB that still answers searches would end the run; an answer to one still resets the count), `TmdbHttp` (the client under `TmdbProvider`'s endpoints; `data/tmdb/dto.rs` holds the responses and turns them into domain models) fails every later request of the run at once (`Unreachable`), and `app` stops before any file when the credential check gets no answer.
    - **Aliases**: TMDB's search results carry no aliases, and an alias may be the only title that matches (a romaji anime name). So `MatchSearch::search_for` scores a search's results, and when aliases could change the winner (`aliases_can_change_winner`: no winner yet, or a result that awaits aliases could reach the winner's score with an exact title at its own year), has the provider fetch the alternative titles of up to 3 results whose title and original title don't resemble the query (`awaiting_aliases`, `with_alternative_titles`, `MAX_ALT_TITLES_LOOKUPS`), so the matcher ranks the results with them. The winner is the one the lookups would give; a runner-up show that only an alias names may be missing. These lookups are optional: a shorter request timeout, no retry on a timeout, and one that fails (no answer, or an HTTP error other than 404) fails the search, unless a result already resembles the query. One with no answer, or a 429 after its retries, also ends that search's lookups; after another HTTP error the next ones go on.
    - **Failures**: a search that fails (timeout, HTTP error, network error) counts the file as failed, not skipped, and a failed show search is not cached, so the next episode searches again. The same holds for the IMDb lookup the Plex template needs (`get_external_ids`): a failure fails the file and isn't cached, while a 404 or a record without an IMDb ID is a cached "no ID" (no tag). With that template, an alias lookup fetches the record's details with the aliases appended (`movie/{id}`, or `tv/{id}` with `external_ids` too) instead of `alternative_titles` alone, and the repository keeps the IMDb ID it brings, as it does the one a record found by ID carries, so that record needs no `external_ids` call; a failed alias lookup keeps nothing.
4. **Consolidate**: `MatchRanker::rank` (`domain/matching/ranker.rs`; pure: it returns how each candidate scored and why none matched, and `MatchSearch::rank` prints them) groups results across providers by media type and TMDB ID (IMDb ID when there is none; never by title, so distinct titles that look alike stay apart), scores them (Levenshtein title similarity, year proximity, multi-provider agreement, provider confidence), and merges each group's IDs into a `CanonicalMedia` "golden record" (`consolidate`), best first. Matches below `MINIMUM_CONFIDENCE_SCORE` are rejected. Every weight and threshold of this ranking, and TMDB's alias-lookup policy, is in `domain/matching/scoring.rs`, whose docs give the formula; a changed value is a deliberate behavior change. For an episode, `core/episode_resolver.rs` (one per processor, sharing the run's `ShowStates` with the show lookup) then finds the episode in the matched shows: it picks the season (the file's own, the season an arc title names, a skip for an arc no season title places, else season 1 with a warning once per folder), looks the episode up in the best match (through its episode groups, below, when the season doesn't have it) and, when the best match has no such season at all, in up to `MAX_FALLBACK_SHOWS` same-titled runner-up shows (`can_stand_in_for`); the show that places a season keeps it for the season's other files. A multi-episode file is extended to its range. It prints as it goes and returns a skip's reason for the processor to report and count.
5. **Format**: `NamingStrategy` (`domain/naming/strategy.rs`: `Plex`, `Jellyfin` (default); there are no user-defined templates) holds template strings; `domain/naming/path_formatter.rs` renders placeholders like `{CleanTitle}`, `{season:2}` (zero-padding), and ID tags (`[tmdbid-{tmdbid}]`, `{imdb-{imdbid}}`) that drop out when their ID is missing. Each template renders one file or folder name.
6. **Organize**: `DefaultFileOrganizer` (`files/organizer.rs`) builds the final path and either moves or hardlinks (`OperationMode`, default `Hardlink`), returning an `OrganizeOutcome`. It never touches the source itself at the target (or a hardlink to it): that is `AlreadyInPlace`, counted as skipped. A different file at the target is `TargetExists` (skipped), or `Replaced` with `-o`/`--overwrite` (hardlink to a temp name, then rename over it). Every target a file of the run was organized to or already was at is claimed for that run (`claimed_targets`, also in `--test`, where nothing is written): a later, different source for it is `TakenInThisRun` (skipped), even with `-o`, so the first file wins and `MOVE` can't lose it. "First" is well defined: `walk_files` visits each directory in the order of `files/name_order.rs` (case-insensitive, numbers by value), never the file system's own listing order, which differs between platforms and file systems. A source whose folder is on another volume than the target's nearest existing folder fails before anything is created (`check_same_volume`; for a symlinked source, the folder of the file it points at in hardlink mode, of the link in move mode), since neither a hardlink nor a rename crosses volumes. `--test` performs a dry run, including those checks.

**Reporting**: each file's path through `MediaProcessor` returns one `FileOutcome` (organized or replaced, already in place, skipped with its reason, failed with its error), and `report` prints its status line and counts it, so each file is counted exactly once. The source and walk errors of `process` (`source_failed`/`source_skipped`) print `Error:`/`Warning:` lines and count the same way. `Stats` is read-only outside: only its `count` changes it.

**Caching**: `MetadataRepository` (`core/repository.rs`) is the only way to the providers for the matchers and the episode resolver: it owns the `MetadataService` and what the run keeps of its answers (in memory, per run, typed keys). Searches (`search` and `search_movies`, each by its exact query and year), alias sets (by `TmdbRecord`, as the lookup answered them: a 404 is kept as none), records found by ID (`find_movie`/`find_show`, by the `MediaId`, `from_title` ignored; "no such record" is kept), seasons, episode groups and IMDb IDs are cached by its rules, and none of them keeps a failed request. The provider still decides per search which results get aliases and only fetches through the repository's `AliasCache`; a cached alias set counts toward `MAX_ALT_TITLES_LOOKUPS`, so it reaches exactly the results a fetch would have. The show cache keeps what the show matcher's ranking decided, under its `ShowKey`: the title and year searched, or, when found by the ID in the path, that ID with the title and year (its season and arc-season notes use that key too, since two shows may share a cleaned title). A show lookup that succeeded but matched nothing is negative-cached (`mark_show_unmatched`); a failed one is not. Seasons are fetched whole (one API call) and cached by show identity (`ShowIdentity`: TMDB ID, else IMDb, else title) and season, so processing a season's worth of episodes costs one season fetch. A season TMDB reports as nonexistent (404) is cached as empty; a fetch that failed (timeout, HTTP or network error) is not cached, and the file counts as failed with the error. When an episode isn't in the TMDB season (typically anime split into cours that TMDB keeps as one season), the resolver falls back to the show's TMDB episode groups (cached per show, like seasons: a failed lookup is not cached and fails the file) and `domain/episode_group.rs` maps the release's S/E onto TMDB's own episode, so the file gets TMDB numbering.

**Domain models** (`domain/model.rs`): `ParsedMediaInfo` (guess from filename) vs `CanonicalMedia` (verified truth from providers). Keep this distinction; the path formatter receives both because parsed info supplies the `{version}` tags (resolution, quality, release group…) while canonical media supplies titles/years/IDs.

### Platform-specific code

Only these have `cfg(windows)` parts; everything else must work the same on both:

- `files/fs.rs`: `create_hard_link` (links the file a symlink points at; never replaces an existing destination), `resolve_symbolic_link`, and `PlatformFileSystem` behind the `MediaFileSystem` trait, which tests replace to inject failures. `std::fs` handles paths past Windows' MAX_PATH itself. Some of its calls do more than the plain Win32 call, so the Windows code makes that call: `rename` would also replace a file another program has open, `remove_file` would delete a read-only file, and `metadata` fails on a symlink WSL made. Use `PlatformFileSystem`, not `std::fs`, for anything touching the source tree or the library.
- `data/tmdb/net/`: the `Transport`. libcurl with Schannel on Windows (the Windows certificate store and its revocation check); ureq with rustls on Linux, trusting the distro's CA bundle (`ca_bundle`), with the proxy chosen by curl's rules (`proxy.rs`). Requests block: there is no async runtime, as files are processed one at a time.
- `platform/`: how the command line is split (`args.rs`: Windows wildcards) and how lines are printed (`console.rs`: line endings, the UTF-8 console).

### Rules that decide matches

Break one of these and files change place without a test of ordinary names failing:

- **Patterns** are plain `regex` ones (`fancy-regex` for the few with lookarounds), with ASCII digits, spaces and word characters: `[0-9]`, `[[:space:]]`, `[[:word:]]`. `\d` takes a digit of any script, and the number is then read with `parse`. `\b` is Unicode's, so a tag glued to a Cyrillic or Japanese title isn't a tag. Text goes through `release_tags::with_spaces` first, which turns `.`, `_` and `＿` into spaces.
- **Titles** are compared by their letters and decimal digits, with `normalized_title`. `char::is_alphanumeric` would also keep `½`, `²` and the vowel signs of Indic scripts.
- **Paths** from the command line go through `files::path::path`; `Path::parent` of a bare name is empty, so use `files::path::folder_of` where a folder is read.
- **Printed text**: users' scripts may read the status lines, and the transcripts pin them. Models print through a hand-written `Display`, not `Debug`.
- **Logging**: the pipeline prints through a `Log`; a nested step takes `log.indent()`, so its lines are indented.
