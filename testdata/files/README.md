# File test data

`name-order.json` holds how Kotlin's `FileNameOrder` sorts names (rust/MIGRATION.md, Phase 5): which file of a folder comes first decides which of two files with the same target keeps it. The names are the corpus's folders and files, the titles the parser read, and edge cases: numbers with leading zeros or past `Long`, case, letters outside ASCII, and characters outside the BMP. It records the whole list sorted, and the sign of the comparison of 3,000 random pairs.

The Kotlin test `FilesExportTest` writes it from a fixed random seed. The test fails when the file differs from what Kotlin gives now, and rewrites it: check the change with `git diff`. The Rust test is `rust/tests/files_parity.rs`. The organizer and the folder walk depend on the file system, so their Kotlin tests are ported as Rust tests instead (`rust/tests/organizer.rs`, `rust/tests/file_system.rs`).

To run the export, force Gradle, which doesn't see a change in `testdata/`:

```powershell
./gradlew windowsTest --tests "io.github.hospes.plexify.parity.FilesExportTest" --rerun
```

On Linux, use `./gradlew linuxX64Test` with the same arguments.
