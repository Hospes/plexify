# Matching test data

`expected.json` holds what Kotlin's title similarity, year score, score formatting, how a year is read (`String.toIntOrNull()`) and `MatchRanker` give for generated inputs, with the inputs (rust/MIGRATION.md, Phase 2). Doubles are written as the hex of their bits, so the Rust test compares them exactly.

The Kotlin test `MatchingExportTest` writes it. The inputs come from a fixed random seed, the titles of the parser export (`testdata/parser/expected.json`) and edge cases: titles and years in `ExportInputs.kt`, the similarity pairs, score values and `toIntOrNull` texts in `MatchingExportTest.kt` itself. The test fails when the file differs from what Kotlin gives now, and rewrites it: check the change with `git diff`. The Rust test is `rust/tests/matching_parity.rs`.

To run the export, force Gradle, which doesn't see a change in `testdata/`:

```powershell
./gradlew windowsTest --tests "io.github.hospes.plexify.parity.MatchingExportTest" --rerun
```

On Linux, use `./gradlew linuxX64Test` with the same arguments.
