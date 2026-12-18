# Kotlin's Unicode data

`kotlin-unicode.txt` holds the Unicode data Kotlin/Native's text functions and regex use: Kotlin 2.4.20 builds them from Unicode 13.0, while Rust's own tables are newer. The Rust port builds this file into the binary (`rust/src/kotlin/unicode.rs`), so its character checks, case mappings and regex classes follow Kotlin's.

The Kotlin test `UnicodeExportTest` writes the file; its KDoc describes each kind of line. Kotlin is frozen, so the file shouldn't change. If the test fails, it has rewritten the file: check the change with `git diff`. To run it, force Gradle, which doesn't see a change in `testdata/`:

```powershell
./gradlew windowsTest --tests "io.github.hospes.plexify.parity.UnicodeExportTest" --rerun
```

On Linux, use `./gradlew linuxX64Test` with the same arguments.
