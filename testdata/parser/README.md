# Filename parser test data

Shared by the Kotlin and Rust tests of the Rust migration (rust/MIGRATION.md, Phase 1).

| File | What it holds | Who writes it |
|---|---|---|
| `inputs-kotlin-tests.json` | The file names (with their folders) of the Kotlin parser test classes `MovieFilenameParserTest`, `EpisodeFilenameParserTest`, `MediaIdParserTest` and `PathFormatterTest` that are written out as text, and the one `DefaultFileOrganizerTest` parses. Extracted once; names the tests build in code are not in it | by hand from now on (the Kotlin tests are frozen) |
| `inputs-edge-cases.json` | Names at the edges of the rules: other scripts, odd spacing, combining marks, each with its reason (`why`) | by hand |
| `expected.json` | Each input, with what the Kotlin parser makes of it | `ParserExportTest` (Kotlin) |

The Kotlin test `ParserExportTest` also reads the corpus names (`CorpusNames.kt`). It fails when `expected.json` differs from what the Kotlin parser gives now, and writes the new file. The Rust test `rust/tests/parser_parity.rs` parses every input of `expected.json` and compares the result field by field.

## Adding a case

1. Add the name to `inputs-edge-cases.json`, with a `why`. Don't use the years 2028 to 2031: whether they count as release years changes with the clock, and `ParserExportTest` rejects them.
2. Run the export. Gradle doesn't see a change in `testdata/`, so force the test to run:

   ```powershell
   ./gradlew windowsTest --tests "io.github.hospes.plexify.parity.ParserExportTest" --rerun
   ```

   On Linux, use `./gradlew linuxX64Test` with the same arguments. The first run fails and rewrites `expected.json`; check the change with `git diff`.
3. Run the Rust tests in `rust/`: `cargo test`.
