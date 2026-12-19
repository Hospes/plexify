# Corpus test data

These files hold what Kotlin's pipeline does with the corpus (rust/MIGRATION.md, Phase 4): real release names through the real parser, processor, `TmdbProvider` and organizer (in test mode), against the hand-written TMDB of `CorpusTmdb.kt`, as `CorpusTest`, `RequestBudgetTest` and `ImdbIdFromAliasLookupTest` run them.

- `tmdb.json` holds each fake TMDB: the body it answers for each request key (the path and its parameters, sorted by name, without `api_key`, `page`, `include_adult` and `external_source`, or the path alone), and the keys it answers with a 404 on purpose. Any other request gets TMDB's 404 too, and fails the test: the fixture has no answer for it.
- `runs.json` holds each run: its names and naming template, everything it printed (concise and verbose, with the temporary folders as `<source>` and `<library>`), every request in order (path and parameters), its counts, and where each file went, as `CorpusTest` describes it.

The runs are `CorpusTest`'s three corpora with both templates, its round trip (every name those runs write, run again), the scenarios of `RequestBudgetTest`, and the show of `ImdbIdFromAliasLookupTest` by its alias and by its title, with and without an IMDb ID.

The Kotlin test `CorpusExportTest` writes both files. It fails when a file differs from what Kotlin gives now, and rewrites it: check the change with `git diff`. The Rust test is `rust/tests/corpus_parity.rs`: it runs the same names through the Rust pipeline against the same answers, and checks that each run prints the same lines, sends the same requests in the same order, counts the same and files each name in the same place.

To add a name, add it to `CorpusNames.kt` and what TMDB answers for it to `CorpusTmdb.kt` (see the comment there), then run the export. Force Gradle, which doesn't see a change in `testdata/`:

```powershell
./gradlew windowsTest --tests "io.github.hospes.plexify.parity.CorpusExportTest" --rerun
```

On Linux, use `./gradlew linuxX64Test` with the same arguments.
