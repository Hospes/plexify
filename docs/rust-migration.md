# The move from Kotlin to Rust

Plexify was written in Kotlin/Native until 0.6.8 and rewritten in Rust in December 2026. This is the plan the rewrite followed, kept as its record. The Kotlin code is gone from the source tree; the tag `0.6.8` has it.

What is still of use:

- [Accepted differences](#accepted-differences): what a user may notice after 0.6.8.
- [Kotlin bugs found](#kotlin-bugs-found): bugs of 0.6.8 and earlier. None of them is left in the Rust version.
- [Decisions](#decisions), with their reasons.

The rules, branches and phases describe the time of the port. Paths in them are of that time: the Rust project was in `rust/`, and the Kotlin one in the repository root. How to set up and work on the project today is in [setup.md](setup.md) and [CLAUDE.md](../CLAUDE.md).

## Goal

A Rust binary that does everything the Kotlin one does: the same functions, the same matches, the same library paths. How it does that is Rust's own: where Rust has a better way than the Kotlin code, take it. Then it replaces the Kotlin binary in releases.

Why: smaller binaries, Tier 1 build targets on Windows and Linux (Kotlin's `mingwX64` is Tier 3), no JVM or Gradle at build time, and no Win32 workaround code. Kotlin/Native was never a speed problem: Plexify waits for TMDB, not for the CPU.

## Rules

1. **Same functions, same matches, same library paths.** Everything the README promises works, each file is matched to the same movie or episode, and it gets the same path in the library, so existing libraries stay whole. Options, exit codes and what counts as organized, skipped or failed stay the same too. Texts may differ, and so may the quirks of Kotlin's libraries (Clikt, Mordant, Ktor, kotlinx, its regex engine and Unicode tables): prefer std or a well-known crate to code that copies them. Until 2026-12-22 the rule was identical behavior, so Phases 0 to 7 copied more than this one asks for; [Phase 8](#phase-8-clean-up-before-the-switch) removes it.
2. **Kotlin is the reference, and it is frozen.** When Kotlin and Rust disagree on a match, a path or what a function does, Kotlin is right. During the migration:
   - No features and no fixes go to `main`.
   - No Dependabot PRs are merged into `main`: a Kotlin or Ktor bump would change the reference itself, its regex engine included.
   - No releases are made from `main`.
3. **Bugs in the app's own rules are ported as they are.** A Kotlin bug that decides a match or a path is copied into Rust, written down under [Kotlin bugs found](#kotlin-bugs-found), and fixed after the switch: a port that also changes results can't be checked against Kotlin. A bug of a Kotlin library isn't copied.
4. **Every step passes its parity gate before it merges.** The gates are listed with each phase.
5. **The differences a user may notice are listed below.** A change that adds one adds its row.

### Accepted differences

| What | Why |
|---|---|
| The text of `--help` and of a rejected command line | Kotlin prints Clikt's, Rust clap's. Clikt lists every problem of a command line, clap stops at the first. The exit status is the same, 0 for the help and 1 for a rejected line. |
| Colors, and special characters in what a run prints | Kotlin's Mordant colors the help and errors on some consoles. In a run's first lines (the header, the overrides) it drops escape sequences and turns tabs into spaces. Rust never prints colors, and prints a title or path as it is. |
| The shell-completion script | With `_PLEXIFY_COMPLETE` set, Clikt prints a completion script for bash, zsh or fish and exits. Rust ignores the variable. |
| Command lines read differently | A value after a short name and `=` (`-s=5`, `-t=Dune`) is read without the `=`; Kotlin takes `=5` for the value. An argument `@name` is a path; Kotlin reads more arguments from the file `name` (undocumented). A path with a `=` that starts with `/` or `+` (`/a=b`) is a path; Kotlin rejects it as an unknown option. `-v` and `-h` next to a wrong option or value give the error; Kotlin prints the version or the help. `-v -h` prints the help. |
| How paths are read and printed | On Windows Kotlin joins a path's parts with `/` (`D:\lib/Show`); Rust writes every path with `\`, also one typed with `/`. Doubled separators and a `.` in the middle of a typed path aren't printed. A `\\?\` destination works, where Kotlin fails every file; so does a source with a `.` after a file's name (`Movie.mkv/.`), which Kotlin skips on Windows and fails on Linux. A bare drive (`D:`) as the source is the whole drive, where Kotlin looks in the drive's current folder and often finds nothing. For sources given by bare file names, the warning that no season was found comes once, not once per file. |
| The system's own error texts | Kotlin prints the text of glibc on Linux, and on Windows the system's with `(error 5)`. Rust prints what `std::io::Error` gives, with `(os error 5)` on both; on Linux the text is musl's, which words some errors another way (`Cross-device link`). |
| Folder names of unusual source paths | For a `.` in a typed path (`Season 02/.`) Kotlin takes `.` for a folder's name, so it misses the season and the ID in the names around it, and files the episodes under season 1. Rust reads them: a run over such a source files the episodes under season 2, next to the ones Kotlin filed wrongly. For a file right in a network share (`\\nas\Season 2\ep.mkv`) or in one of its folders, Kotlin reads the share's name as a folder's; Rust doesn't. |
| The wording of network errors (connection, TLS, DNS) | Kotlin prints curl's reason. Rust's HTTP client has its own messages. The kind of failure and how the file is counted must still match. |
| The error text for a TMDB body that isn't what Plexify asked for (not JSON, a field missing or of the wrong type) | Kotlin prints kotlinx's message; Rust says which lookup failed, and the missing field or the place in the body. The kind of failure must still match. |
| JSON that TMDB doesn't send | Kotlin also reads unquoted text, a number where a text is due (or the other way round), numbers like `1e2`, and a key given twice (Rust reads that only in an item of `search/multi`); Rust fails, as for a body that isn't JSON. The other way round, Kotlin fails when a field it never uses is missing or wrong, such as the ID of an episode, and Rust doesn't look at it; Rust also skips an item of `search/multi` that is no object or whose `media_type` is no text, and reads an empty list in place of an object that holds only lists as an empty one. |
| A TMDB body in a charset other than UTF-8 | Kotlin decodes it in the charset of its `Content-Type`; Rust reads it as UTF-8. TMDB sends UTF-8. |
| On Linux, how the name `api.themoviedb.org` is looked up | The Kotlin binary uses the system's glibc, which follows `/etc/nsswitch.conf` and `/etc/gai.conf`. The static musl binary reads `/etc/hosts` and `/etc/resolv.conf` itself and ignores both files, so a lookup set up only through NSS (LDAP, mDNS, a custom module) doesn't apply. A lookup that fails is a connection error in both. |
| HTTP below the TMDB client: redirects, compression, request headers, how a `Content-Type` is parsed, a `Content-Length` that doesn't fit, a body cut off mid-transfer | Rust uses its HTTP clients' own behavior (curl on Windows, ureq on Linux) instead of copying Ktor's. What TMDB is asked, the retries, timeouts and unreachable counter, and the results must still match. |
| On Linux, details of a proxy from the environment | Rust chooses the proxy by curl's rules: `https_proxy`, else `all_proxy`, unless `no_proxy` names TMDB; `http_proxy` alone doesn't count. SOCKS differs: `socks://` means SOCKS5 in Rust and SOCKS4 in curl, Rust sends no user name to a SOCKS4 proxy, and a SOCKS5 login needs both a user and a password. An address with a mistake that curl repairs (`http:/proxy:3128`) is an error in Rust. |
| On Linux, a kept connection that TMDB closes just as the next request goes out | curl tries again on a new connection; ureq's request fails, and so does the file. Rare, and the next run files it. |
| Names with unusual characters | Letters outside the basic plane (`𝔸`), letters added in Unicode 14 and later, look-alikes of a Latin letter in a tag (`WEBRıP`) and invisible control characters in a name may be read differently. A season glued to a folder name that ends in `ı` or `İ` (`Avrupa YakasıS2`) is read, where Kotlin misses it. A number closing a show title is read as its season also before a full-width underscore (`Overlord II＿[04]`), where Kotlin files the episode under season 1 or finds no match. A year or tag isn't read when it is glued, with nothing between, to a vowel sign of an Indic script (`बाहुबली2015`), a Roman numeral character or `〇` (`Rocky Ⅱ1979`), a zero-width joiner or non-joiner, or an emoji's variation selector (`❤️BluRay`). An emoji counts as one character when titles are compared, not two, which moves a score by a fraction of a point, and names with one may sort differently among full-width ones. A number in digits of another script (`-s ٢`) is refused. |
| A name that starts with a number in square brackets, then a title and a year in round brackets (`[02] The Bourne Supremacy (2004).mkv`) | Rust files it as a movie when the match is sure; Kotlin reads episode 2 of a show with no title, which it skips. With `-t`, `-s` or `--episode-offset`, both read an episode. A few wrong matches are left: an episode whose name fits a movie's title and exact year better than its show's (`Attack on Titan (2015)`, with a later season's year), or whose show TMDB's search doesn't find. See [Kotlin bugs found](#kotlin-bugs-found). |
| How a search's address is written | Kotlin writes a space as `+`, Rust as `%20`. Both mean the same, but TMDB caches them apart, so the weaker candidates `--verbose` lists can differ. |
| On Linux, the connect timeout of a TMDB request | curl's covers the name lookup and the connection together; ureq gives each the full timeout, so a stalled lookup followed by a stalled connection can wait up to twice as long. |
| On Linux, the text of a failed folder listing or folder creation | Kotlin goes through kotlinx-io there, whose messages have their own form ("mkdir failed: …"). Rust prints "Can't list '…': <reason>" or "Can't create directory '…': <reason>". The kind of failure and how the file is counted must still match. |
| In verbose mode, what a file that failed to be organized prints to standard error | Kotlin prints the exception's stack trace. Rust has no stack trace, so it prints the error and then each cause on a `Caused by:` line. The status line and everything on standard output must still match. |

## Branches and PRs

- `main` stays Kotlin-only until the switch.
- `rust/main` is the integration branch. It starts at the `main` commit the migration began from.
- Each step, feature or fix gets its own branch from `rust/main`, named `rust/<topic>` (for example `rust/phase-1-parser`), and a PR into `rust/main`. The PR is squash-merged (the `rust/main` ruleset allows only that, since 2026-12-20), so its title follows Conventional Commits: it becomes the commit's.
- Rulesets protect `rust/main` like `main`: changes land only through a PR, and the branch can't be deleted or force-pushed. The PR must pass `Rust (Linux)`, `Rust (Linux arm64)` and `Rust (Windows)`, and also the Kotlin checks `Build & test (Linux)` and `Build & test (Windows)`, because the test exports on `rust/main` are Kotlin tests.
- At the switch, one PR merges `rust/main` into `main`.
- Commits follow the Conventional Commits rules in CLAUDE.md. Porting existing behavior is `refactor` (no behavior change). Tests are `test`, CI is `ci`, and dependencies and project setup are `build`.
- Dependabot reads only `main`, so it doesn't update `rust/main`: the Actions in `rust.yml` and the Cargo dependencies are updated by hand until the switch.

## Shared test data

Rust tests check against the same data as the Kotlin tests:

- **Source of truth:** the Kotlin code. On `rust/main`, small Kotlin tests export what it gives for a set of inputs to `testdata/` at the repository root (JSON or plain text). Where a function reads names, the inputs are the names the existing Kotlin tests use, plus real names and edge cases (Phase 1). Where it takes structured inputs (search results, records, templates), the export tests generate them from a fixed seed, real titles and edge cases, and add explicit cases for the branches random inputs rarely reach (Phase 2). Each export test fails when the committed file differs from what Kotlin produces now. This adds test code on `rust/main` only: the Kotlin app code stays unchanged.
- **Rust tests** read `testdata/` and must pass every case.
- Kotlin is frozen, so each export is written once, before its phase starts.
- Gradle doesn't see a change in `testdata/`: after editing an input file, run the export test with `--rerun`. Each folder of `testdata/` has a README that says how.

Exported sets:

- parser cases (movie, episode, path IDs, release groups)
- naming cases (the strategies and `PathFormatter`)
- ranking and scoring cases (`MatchRanker`, title similarity, year scores, score formatting, `EpisodeGroupMapper`)
- the TMDB client's behavior against a fake TMDB (requests, retry waits, results, errors, log lines)
- the corpus: what the hand-written TMDB of `CorpusTmdb.kt` answers, and each run of `CorpusTest`, `RequestBudgetTest` and `ImdbIdFromAliasLookupTest` with its output (concise and verbose), requests, counts and library paths (Phase 4)
- the transcripts of `TranscriptTest` (concise and verbose), read from its source, which `TranscriptTest` checks against Kotlin (Phase 4)
- the command line: what the Kotlin binary prints, and its exit status, for about 100 command lines (`testdata/cli/`, Phase 6). `App` reads its options as a Kotlin object that also runs the command, which can't be tested without TMDB, so a script records the binary itself instead of an export test.
- a long list of real filenames for differential runs (the corpus names; a listing of a real library isn't available, see Phase 1)
- parser edge cases, each with its reason

## Known traps

- **Regular expressions.** The patterns are plain Rust ones since Phase 8: `regex`, and `fancy-regex` for the 8 that look ahead or behind. Three things keep them matching what Kotlin's do: digits are `[0-9]`, since `\d` takes a digit of any script and the number is then read with `parse`; spaces and word characters are ASCII (`[[:space:]]`, `[[:word:]]`), as in Kotlin; and `\b` is Unicode's, so a tag glued to a Cyrillic or Japanese title isn't a tag. Rust's `\b` counts more characters as part of a word than Kotlin's (marks, joiners, letter numbers, `＿`); of these only `＿` is used as a separator, so it becomes a space, as `.` and `_` do (`with_spaces`).
- **Comparing titles.** A title is compared by its letters and decimal digits, `[\p{L}\p{Nd}]`, as in Kotlin. `char::is_alphanumeric` would also keep `½`, `²` and the vowel signs of Indic scripts, and so change scores.
- **Printed text.** The transcripts print Kotlin's own formats, for example `Movie(title=Inception, year=2010, imdbId=null, tmdbId=27205)`. Rust must print exactly that, with a hand-written `Display`, not `Debug`.
- **Comparing doubles.** Kotlin puts NaN above every number and -0.0 below 0.0. A score is never either, so `f64::total_cmp` and `f64::max` give the same order.
- **Numbers.** Scores print as `25.00`. Rounding of halves must match Kotlin's (`roundToInt` is `floor(x + 0.5)`, and the fraction is taken with `mod`).
- **Sorting.** `FileNameOrder` (case-insensitive, numbers by value) decides which file wins a target. Rust must sort exactly the same, including ties.
- **Paths.** They are built and cut with `std::path`. A path from the command line goes through `files::path::path`, which drops doubled and trailing separators; `Path::parent` of a bare name is empty, so use `files::path::folder_of` where a folder is read.
- **Windows file calls.** Some `std::fs` calls on Windows do more than the Win32 call Kotlin makes: `rename` also replaces a file another program has open, `remove_file` also deletes a read-only file, and `metadata` fails on a reparse point it can't follow (such as a symlink WSL made), which Kotlin reads as a file. `files::fs` makes Kotlin's calls there.

## Technical choices (proposed)

| Need | Kotlin today | Rust (proposed) |
|---|---|---|
| CLI | Clikt (with Mordant for its output) | `clap` (`src/cli/`) |
| JSON | kotlinx.serialization | `serde` with `derive`, and `serde_json` |
| Regex | Kotlin `Regex` | `regex`, plus `fancy-regex` for lookarounds |
| HTTP | Ktor + curl, coroutines | blocking, no async runtime (files are processed one at a time): libcurl with Schannel on Windows (the `curl` crate, built in statically), `ureq` with `rustls` and `ring` on Linux |
| HTTPS certificates | Schannel on Windows (the Windows certificate store, with Schannel's default revocation check); on Linux, `SSL_CERT_FILE`, then `CURL_CA_BUNDLE`, then the first CA bundle found in a list of distro paths | the same: Schannel through libcurl on Windows; on Linux, rustls trusting only the bundle Kotlin picks, with no revocation check, as curl with OpenSSL does by default |
| Files | kotlinx-io + Win32 wrappers in C | `std::fs`, which handles long Windows paths itself; on Windows, `windows-sys` for the calls Kotlin makes itself (attributes, reparse tags, creating folders, moving, deleting) and for file identities |
| Built-in TMDB key, version | `buildconfig` plugin, `git describe` in Gradle | a `build.rs` script that reads the same sources |

Each choice is confirmed when its phase starts, against the crate's own docs.

## Phases

### Phase 0: groundwork

- [x] Create the Cargo project in `rust/` (`cargo init rust --name plexify`, because the folder already holds this plan)
- [x] Ignore `rust/target/` in the root `.gitignore`
- [x] Pin the Rust version in `rust/rust-toolchain.toml` (1.100.1, with `rustfmt` and `clippy`)
- [x] Commit `rust/Cargo.lock`
- [x] Add CI jobs for Rust on Linux and Windows: `cargo fmt --check`, `cargo clippy` and `cargo test`, where lint warnings fail the job. They run on PRs into `rust/main` and on pushes to it.
- [x] Add a Rust section to CLAUDE.md on `rust/main`: commands, and a pointer to this plan
- [x] Add rulesets for `rust/main` (see [Branches and PRs](#branches-and-prs))

**Gate:** the empty project builds, and CI passes on both systems.

### Phase 1: parsing

`ParsedMediaInfo` and the other models, `ReleaseTags`, `MediaFilenameParser` with the episode and movie parsers, `ReleaseGroupReader`, `PathIdReader`.

- [x] Export the parser cases to `testdata/` (`testdata/parser/`, written by `ParserExportTest`)
- [x] Port the parsing code (`rust/src/domain/`, on the Kotlin rules of `rust/src/kotlin/`)
- [x] Differential run: both versions parse the real-filename list, and the outputs are compared. The export is that run: the corpus names (real release names from the October 2026 audit), every name of the Kotlin parser test classes and the edge cases, 412 in all. A listing of a real library isn't available (the maintainer's library folders are empty since October 2026); more real names can be added to `testdata/parser/` at any time.

**Gate:** every exported case passes, and the differential run shows no differences.

### Phase 2: naming and ranking

`NamingStrategy`, `PathFormatter`, `TitleSimilarity`, `MatchScoring`, `MatchRanker`, `EpisodeGroupMapper`.

- [x] Export the naming, ranking and scoring cases (`testdata/matching/`, `testdata/naming/`, `testdata/episode-groups/`). These functions take structured inputs (search results, records, episode groups), so the export tests generate them: from a fixed random seed, the titles of the parser export, and edge cases: custom templates that reach the formatter's other branches, long and odd titles, arcs, season titles, years that aren't numbers, NaN and infinite confidences, years at `Int`'s limits, weak matches under the confidence minimum, titles cut exactly at a space, and episode groups that disagree.
- [x] Port the code (`rust/src/domain/matching/`, `naming/`, `episode_group.rs`)

**Gate:** every exported case passes, with the same scores to the last printed digit. Scores are compared as the bits of the double, so they are equal, not only equal when printed.

### Phase 3: TMDB client

The DTOs, `TmdbCredentials`, `TmdbHttp` (timeouts, retries on 429, the unreachable counter, URL redaction), `TmdbProvider`, `TmdbMappers`, `MetadataService`. HTTP goes through a small trait, so tests use a fake client, like Ktor's `MockEngine` in Kotlin.

- [x] Pick the HTTP client and check its certificate support, including revocation checks on Windows (Schannel checks revocation by default, and the Kotlin binary's HTTPS request fails when the revocation server can't be reached). No pure-Rust TLS stack checks revocation as Schannel does (the whole chain, failing when the server can't be reached), so Windows uses libcurl with Schannel, as Kotlin does. Linux uses ureq with rustls: Kotlin's curl there checks no revocation and trusts one CA file, which rustls can do too, in a smaller binary than libcurl with a static OpenSSL. Test binaries that make one HTTPS request measured 0.6 MB (curl and Schannel on Windows), 2.1 MB (ureq and rustls with ring on Linux) and 6.5 MB (curl and OpenSSL on Linux).
- [x] Export the client's behavior (`testdata/tmdb/`, written by `TmdbExportTest`): 500 scenarios of calls to `TmdbProvider` and `MetadataService` against a fake TMDB that answers from a fixed seed, with every request, retry wait, result, error and log line. The answers cover the cases of the `Tmdb*Test` classes: bodies with missing, null, empty and numeric values, 401, 404, 429 with odd Retry-After values, 500, timeouts, connection errors, bodies that aren't JSON or lack required fields at any depth, outages that trip the unreachable counter, and the alias lookups with and without a cache. They also cover `media_type` anywhere in a search result. Cancellation has no Rust counterpart: the client blocks, and Ctrl+C ends the process.
- [x] Port the code behind a `Transport` trait (`rust/src/data/`, `rust/src/domain/metadata_service.rs`, `rust/src/logging.rs`), with a reader that applies kotlinx's lenient JSON rules (`rust/src/data/json.rs`)
- [x] The real transport (`rust/src/data/tmdb/net/`), including the certificate lookup on Linux (`SSL_CERT_FILE`, `CURL_CA_BUNDLE`, the distro paths). Below the certificates, each client works its own way (redirects, proxies, compression). `tests/transport.rs` checks what it sends and what it makes of a redirect, a body cut short and a closed port, against a local server. `tests/tmdb_live.rs` checks it against the real TMDB (ignored by default; it needs `TMDB_API_ACCESS_TOKEN`). Run its binary directly to try `SSL_CERT_FILE`: cargo replaces a value that names no file.

**Gate:** every exported scenario passes: the same requests, retry waits, results, errors and log lines. The requests for the corpus (`RequestBudgetTest`) need the processor, so they move to Phase 4's gate.

### Phase 4: pipeline

Comes after Phase 5: its gate compares transcripts and corpus paths, which go through the organizer and the folder walk.

`MetadataCache`, `MetadataRepository`, `MatchSearch`, `MovieMatcher`, `ShowMatcher`, `EpisodeResolver`, `MediaProcessor`, `FileOutcome`, logging.

- [x] Export the corpus and the transcripts (`testdata/corpus/`, written by `CorpusExportTest`; `testdata/transcripts/`, written by `TranscriptExportTest`). The corpus export holds what the hand-written TMDB answers and every run of `CorpusTest`, `RequestBudgetTest` and `ImdbIdFromAliasLookupTest`: its output, concise and verbose, every request in order, its counts and where each file went. The transcripts are read from `TranscriptTest`'s source, which `TranscriptTest` checks against Kotlin; their scenarios are code, ported by hand.
- [x] Port the code (`rust/src/core/`)
- [x] Port the processor scenarios (`tests/transcripts.rs`, `tests/processor_lookups.rs`, `tests/processor_searches.rs`, `tests/processor_failures.rs`), the Linux `UnsupportedSourceTest` included. `LookupCancellationTest` cancels the run's coroutine, which has no Rust counterpart (the client blocks, and Ctrl+C ends the process); its two tests became tests of the request each run makes first after the search.
- [x] The requests for the corpus match Kotlin's (`RequestBudgetTest`), moved here from Phase 3: `tests/corpus_parity.rs` checks every request of every corpus run, in order

**Gate:** the corpus blocks and all transcripts match character for character.

### Phase 5: files

Done before Phase 4, whose gate needs the organizer.

`FileSystemUtils`, `walkFiles` with `FileNameOrder`, `DefaultFileOrganizer` (hardlink, move, overwrite, claimed targets, same-volume check), Windows long paths and symlinks.

- [x] Export the name order (`testdata/files/`, written by `FilesExportTest`): the corpus's folders and files, the parsed titles and edge cases, sorted, and 3,000 compared pairs
- [x] Port the code (`rust/src/files/`) on `std::fs`, which handles Windows paths past MAX_PATH itself; on Windows, Kotlin's own Win32 calls through `windows-sys` with `\\?\` paths. Paths are joined with `/`, as kotlinx-io joins them (`files::path`)
- [x] Port `DefaultFileOrganizerTest` and `FileSystemUtilsTest`, scenario for scenario (`tests/organizer.rs`, `tests/file_system.rs`), and the Windows test of unreachable link targets. The test of a walk iterated twice became one that two walks record their folders apart: the Rust walk returns a list. The Linux `UnsupportedSourceTest` runs the processor, so it moves to Phase 4.

**Gate:** the tests pass on Linux and Windows CI.

### Phase 6: CLI

`App`: the options with the same names and defaults, the credential check, `--test`, `--version`, the TMDB attribution, the built-in key.

- [x] Port the code (`src/app.rs`, `src/cli/`, `build.rs`): Clikt's reading of the command line (tokens, `@file` argument files, environment variables, value conversions, the errors and their order, `-v` and `-h` first), what Mordant does to a printed line (escape sequences, tabs, NEL), and Windows' line endings (CRLF on both streams, as the C runtime writes them). `build.rs` bakes in the version and the built-in TMDB key from Gradle's sources.
- [x] Record the Kotlin binary on 130 command lines (`testdata/cli/`): usage errors, help, version, argument files, echoed text (emoji before a tab included), runs and credentials, and Windows command lines as typed (msvcrt's quoting rules and wildcards, which the Kotlin binary's C runtime expands: `src/kotlin/args.rs` asks msvcrt.dll for the same split). `tests/cli_parity.rs` checks each, and the two release binaries printed the same bytes for the first 111 (but the version, whose length moves a tab in one case). The run's own errors (no key, a rejected key, no answer) can't be recorded, since the binary has a key and TMDB answers: tests check them against App.kt's text.
- [x] Side-by-side run: both release binaries ran with `--test` on 315 empty files with the corpus's real release names, against the real TMDB, at the same moment, with each template, concise and verbose. The outputs were the same, byte for byte, but the version. Real files aren't at hand (the maintainer's library folders are empty since October 2026).
- [ ] The maintainer checks the matches on real releases

**Gate:** the side-by-side run and the maintainer's check.

### Phase 7: switch

On hold from 2026-12-22 to 2026-12-23, for Phase 8. The Kotlin code goes first, on `rust/main` (decision of 2026-12-23), so the switch itself changes only `main`.

- [x] Release workflow builds the Rust binaries (Linux x64, Linux arm64 on a native arm64 runner, Windows x64), with the same asset names. `build.rs` takes the version from `git describe`, as Gradle does: the tag's checkout has the tag, and the workflow checks that each binary reports it (all three now run on their runner). The TMDB requests' `User-Agent` (`plexify/<version>`) takes it too. The built-in key comes from the `TMDB_API_KEY`/`TMDB_API_ACCESS_TOKEN` secrets in the environment. Rust CI also runs on an arm64 runner (`Rust (Linux arm64)`) and builds the static release binary on both Linux runners, so a problem with either shows before a release.
- [x] Decide: static Linux binary (musl) or glibc as today. **Static musl** (decision of 2026-12-20). The Kotlin binaries need glibc 2.19 (x64) or 2.25 (arm64), from Kotlin/Native's sysroots; a Rust glibc build made on Ubuntu 24.04 needs glibc 2.34 (Ubuntu 22.04, Debian 12), so it would stop working on older systems. The musl build needs no library at all, for 3% more size (x64: 3.83 MB against 3.71 MB). musl's error texts differ from glibc's ("Cross-device link" for "Invalid cross-device link"), so a failed file operation took glibc's text from a table until Phase 8. Its name lookup differs too (accepted differences).
- [x] Decide: link the C runtime statically on Windows (`-C target-feature=+crt-static`). By default an MSVC build needs `vcruntime140.dll`, which a clean Windows may not have; the Kotlin exe doesn't need it. **Static** (decision of 2026-12-20), set in `rust/.cargo/config.toml`: the exe imports only DLLs that come with Windows (kernel32, ntdll, advapi32, bcrypt, bcryptprimitives, crypt32, secur32, ws2_32, iphlpapi, and the API set `api-ms-win-core-synch-l1-2-0`), for 0.2 MB more. Not run on a clean Windows: no clean machine or Windows Sandbox was at hand.
- [x] Measure the binary size with and without the size settings in `[profile.release]`, keep what helps, and compare with the last Kotlin release. Every setting helps, so all stay. Windows, with the static C runtime: 2.64 MB with them all; 2.93 MB without LTO, 3.13 MB with unwinding, 3.45 MB at `opt-level = 3`, 4.41 MB with Cargo's defaults. The Kotlin 0.6.8 exe is 10.1 MB. Linux (musl, all settings): 3.83 MB on x64.
- [x] Prepare the CI switch on `rust/main`, through a `rust/<topic>` PR (nothing goes to `main` before the switch PR): add `main` to the branches of both triggers in `rust.yml` (`branches: [rust/main, main]`), so the switch PR runs the Rust checks, and put the Rust checks in `REQUIRED_CHECKS` of `scripts/check-ci-passed.sh` (next to the Kotlin ones, which stay until the Kotlin code goes), `Rust (Linux arm64)` included, as the Kotlin check covers arm64 too. The gate also waits for a pending `rust.yml` run.
- [x] Add `Rust (Linux arm64)` to the required checks of the `rust/main – safety` ruleset.
- [ ] When the switch PR is opened, add `Build & test (Linux arm64)` to the required checks of the `main – safety` ruleset. (Not the `Rust (…)` checks this step named before: they no longer run, and a required check that never runs blocks a PR for ever.)
- [ ] Merge `rust/main` into `main` by rebase, wait for CI there, and push the version tag on the tip of `main` (the rebase makes new commits, and the release gate accepts only commits on `main`). The release needs a "What changes for users" note; check the generated notes right after it is published, since the port's many `refactor` commits say nothing to users.
- [x] Add a `cargo` entry to `.github/dependabot.yml`, and drop the `gradle` entry. Prepared on `rust/main`: Dependabot reads only `main`, so it takes effect with the switch.
- [x] Remove the Kotlin code, Gradle and its CI on `rust/main`, move the Rust project to the repository root, and update README and CLAUDE.md. One `ci.yml` has the check names `main` already requires (`Build & test (Linux)`, `Build & test (Windows)`) and `Build & test (Linux arm64)`, and builds and packs the release files on every PR, with the same actions as the release workflow.

### Phase 8: clean-up before the switch

An independent comparison of both versions (2026-12-22) found Rust functionally complete, three differences to fix, and about 5,500 lines that copy Kotlin's libraries instead of doing something for the user. Each step is a PR of its own, done while the Kotlin binary is there to compare with.

- [x] Fix the three differences: the proxy on Linux (`http_proxy` alone was used, `no_proxy` misread), the console code page on Windows (piped output was garbled), and a symlink to a path that isn't valid Unicode
- [x] Regex and Unicode: `regex`, `fancy-regex` and std instead of `rust/src/kotlin/pattern.rs`, `text.rs`, `unicode.rs` and the Unicode data. The export tests no longer make the inputs that only pinned Kotlin's engine: 28 parser cases, and titles, years and dates with characters outside the BMP, letters of Unicode 14, control characters or digits of other scripts.
- [x] JSON: `serde` with `derive` instead of `data/json.rs` and the readers in `dto.rs`. A search result without a `media_type` is still skipped, not an error. The TMDB export no longer writes numbers in ways only kotlinx reads; its damaged bodies lack a key, or have a null or a list in place of a value.
- [x] Command line: `clap` instead of the copies of Clikt and Mordant (`rust/src/cli/`). `-tp`, `-tj` and the error for `-tc` stay (clap alone would read `-tp` as the title "p"), as do exit status 1 for wrong arguments, the last of a repeated option winning, negative offsets, options between the paths, and wildcards on Windows. Its flags for the version and the help aren't clap's own, which would answer the typos `-verbose` and `-hardlink` with the version or the help and status 0. Cases that only pinned Clikt and Mordant are gone from `testdata/cli/`: argument files, tabs and escape sequences, the order of errors.
- [x] Paths and system error texts: `std::path` and the system's own texts instead of `libgen.rs`, `glibc_errors.rs` and most of `path.rs`

What stays, since it decides where a file goes: the parsing rules, tags and years, scoring, episode and arc logic, caching rules, title cleaning and shortening, the file order, and the organizer's rules for existing files, volumes and symlinks.

Test data: a case under `testdata/` that only pins a quirk of a Kotlin library goes, or gets Rust's result, one by one and with the reason in the PR. A case that pins a match or a path stays.

**Gate of each PR:** both release binaries run with `--test` on the corpus's 315 release names and on names in other scripts, against the real TMDB: every file has the same match and the same library path.

## Decisions

| Date | Decision |
|---|---|
| 2026-12-18 | Rewrite in Rust, in this repository, under `rust/`. |
| 2026-12-18 | Identical behavior is the only rule; the structure may differ. |
| 2026-12-18 | `rust/main` is the integration branch; step PRs go into it; it merges into `main` at the switch. |
| 2026-12-18 | Kotlin is fully frozen during the migration: no fixes, no Dependabot merges and no releases on `main`. |
| 2026-12-18 | Accepted differences: the `--help` layout and the wording of network errors. |
| 2026-12-18 | HTTPS uses the same certificates as today. |
| 2026-12-18 | PRs into `rust/main` must also pass the Kotlin checks. |
| 2026-12-18 | HTTPS: libcurl with Schannel on Windows, ureq with rustls on Linux. |
| 2026-12-18 | Accepted differences added: TMDB's JSON error text, non-standard JSON, non-UTF-8 bodies, and the Linux connect timeout. |
| 2026-12-18 | Accepted difference added: a number with an unsigned exponent read as text. |
| 2026-12-19 | Phase 5 (files) comes before Phase 4 (pipeline), whose gate needs the organizer. |
| 2026-12-19 | Accepted difference added: the text of a failed folder listing or creation on Linux, where Kotlin uses kotlinx-io's wording. |
| 2026-12-20 | Accepted difference added: in verbose mode, a file that failed to be organized prints its error and causes to standard error, not a stack trace. |
| 2026-12-20 | Rust PRs into `rust/main` are squash-merged; `main` stays rebase-only. |
| 2026-12-20 | Release binaries: static musl on Linux, the C runtime linked statically on Windows, all size settings kept. |
| 2026-12-20 | The CLI copies Clikt's reading of the command line, errors included, with a parser of its own instead of clap (which also can't name an option `-tp`). Not copied: colors, the console-width help layout, the shell-completion script. Accepted differences added for those. |
| 2026-12-18 | The HTTP layer doesn't copy Ktor: it uses the Rust clients' own behavior, and HTTP errors are handled apart if any show up. Only the TMDB client above it must match Kotlin. |
| 2026-12-22 | The rule is the same functions, matches and library paths, not identical behavior: Rust uses its own solutions where they are better. The switch is on hold; Phase 8 first fixes the differences found and removes the copies of Kotlin's libraries. |
| 2026-12-22 | clap reads the command line instead of the parser of 2026-12-20; a small step before it writes out `-tp`, `-tj` and `-tc`. |
| 2026-12-23 | The bug with numbered movie names (`[02] The Bourne Supremacy (2004)`) is fixed in Rust before the switch, as an exception to rule 3. Accepted difference added. |
| 2026-12-23 | Such a name may also be an episode's (`[12] Overlord (2015)`), and the first version filed some as wrong movies. So it is an episode's with `-t`, `-s` or `--episode-offset`, as in Kotlin, and without them a movie's only when the match is sure; else it is skipped. |
| 2026-12-23 | The switch goes ahead. The Kotlin code is removed on `rust/main` before it, not after, and the Rust project moves to the repository root. |
| 2026-12-23 | The recorded results in `testdata/` stay as they are: the tests compare with what 0.6.8 did. Nothing writes them again; a deliberate change edits its cases by hand. |
| 2026-12-23 | The built-in TMDB key comes from the environment or `local.properties`; `gradle.properties` is no longer read. |
| 2026-12-23 | CI and the release share two composite actions instead of a reusable workflow, whose jobs would get other check names. No cargo cache: it would save 5 to 28 seconds per build. |

## Kotlin bugs found

Bugs found during the port. The rule was to port one that decides a match or a path as it is and to fix it after the switch. The only one found was fixed before it, and the others weren't ported, so none is left.

| Bug | Status |
|---|---|
| Behind some HTTPS proxies (`HTTPS_PROXY`; one that puts headers such as `Content-Length: 0` in its reply to `CONNECT`), every TMDB lookup that reads a body fails as "TMDB sent a response that could not be read". Ktor's curl engine takes the proxy's `CONNECT` reply headers for TMDB's, so the response has no `Content-Type`. The credential check passes, as it reads only the status. Found in the Phase 3 review, on Windows. | Not ported: the HTTP layer doesn't copy Ktor (decision of 2026-12-18), so Rust works behind a proxy. |
| Mordant writes standard error with `fprintf(stderr, message)`, so a `%` in an error is read as a format: on Windows, `-s 50%` prints "50-32s not a valid integer", and `-s %s` crashes Plexify (segmentation fault). Seen on Windows in the Phase 6 port; Linux runs the same code. | Not ported: Rust prints the message as it is. |
| An escape sequence that a title or path leaves unfinished (`-t $'x\e['`) crashes Plexify when the run prints its header (`IllegalArgumentException: Spans cannot contain ANSI codes`, exit 3). Seen in the Phase 6 port. | Not ported: Rust prints the text as it is. |
| Likely, not seen: on Windows with a system code page other than UTF-8 (65001), a non-ASCII command-line argument, environment variable or argument-file name comes out garbled: Kotlin/Native reads the arguments through C's `main` in the system code page and decodes them as UTF-8, and Mordant reads the environment and opens argument files the same way. Found in the Phase 6 port, from the source. | Not ported: Rust reads them as Windows gives them, in UTF-16. |
| Likely, not yet seen: on Windows with a Chinese, Japanese or Korean system code page (cp932, cp936, cp949, cp950), a file name or folder with characters outside that code page (Cyrillic, U+FFFD, and so on) may crash Plexify or come out garbled. kotlinx-io's `Path.name` and `Path.parent` call mingw-w64's `basename` and `dirname`, which switch the C locale to the system code page and convert the UTF-8 name through `mbstowcs`; that fails there, and the code goes on with an empty buffer. Western and Cyrillic code pages, and UTF-8 (65001), are not affected. Found in the Phase 5 review, from the disassembly and msvcrt's conversions; no such machine was at hand. | Not ported: it is undefined behavior, so it can't be copied, and Rust reads names as they are. |
| A movie whose name starts with its number in a collection in square brackets (`[02] The Bourne Supremacy (2004) BDRip.mkv`) is read as episode 2 of a show with no title, so it is skipped, also with `-t` and `-y`. Found on 2026-12-23 in a dry run on real files. | Fixed in Rust (decision of 2026-12-23): with nothing but bracket tags before the number, and a title and a year in round brackets after it, the name may be a movie's. It is filed as one only when the match is sure: a similar title (`MIN_NUMBERED_MOVIE_SIMILARITY`), a year that fits, no ID in the path that names something else, and no show the name may mean: one that scores as well (`Death Note (2006)` is both, so it is skipped), has a closer title (`The Boys (2020)`, a later season's year), or has as close a title when the movie is from another year. `-t`, `-s` and `--episode-offset` make it an episode, as in Kotlin. An episode has its title before the bracket (`Overlord [02] [1080p]`) or none at all (`[02].mkv`), and one in a season folder, with `END` in the bracket (`[26_END]`) or with a second bracketed number stays an episode. Not covered: a movie with no year in round brackets, and a number without brackets (`02. The Bourne Supremacy (2004)`), which may belong to the title (`12 Angry Men`). |
