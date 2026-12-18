# Naming test data

`expected.json` holds Kotlin's naming strategies (templates, required fields, `toString()`), `isNamedById` for a list of titles, and what `PathFormatter` makes of generated movies and episodes, with the inputs (rust/MIGRATION.md, Phase 2). A path is written as its segments (folders, then the file), or as the error message when Kotlin refuses to name it.

The Kotlin test `NamingExportTest` writes it, from a fixed random seed, the built-in templates and custom templates that reach the formatter's other branches, and the titles in `ExportInputs.kt` and the parser export. It also renders every template with and without a year, and long titles cut at every place around a space. The test fails when the file differs from what Kotlin gives now, and rewrites it: check the change with `git diff`. The Rust test is `rust/tests/naming_parity.rs`.

To run the export, force Gradle, which doesn't see a change in `testdata/`:

```powershell
./gradlew windowsTest --tests "io.github.hospes.plexify.parity.NamingExportTest" --rerun
```

On Linux, use `./gradlew linuxX64Test` with the same arguments.
