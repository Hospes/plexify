# Transcript test data

`transcripts.json` holds the golden transcripts of Kotlin's `TranscriptTest` (rust/MIGRATION.md, Phase 4): everything the processor prints for a scenario, concise and verbose, ending with the run's counts as the CLI's `Done:` line gives them.

`TranscriptTest` keeps them as text in its source and checks that Kotlin prints exactly that text, so the Kotlin test `TranscriptExportTest` reads them from that source, by test name. The scenarios themselves are code: the Rust test `rust/tests/transcripts.rs` ports each one and compares what Rust prints with these lines.

After a transcript changes in `TranscriptTest`, run the export. It fails when the file differs from the transcripts there, and rewrites it: check the change with `git diff`. Force Gradle, which doesn't see a change in `testdata/`:

```powershell
./gradlew windowsTest --tests "io.github.hospes.plexify.parity.TranscriptExportTest" --rerun
```

On Linux, use `./gradlew linuxX64Test` with the same arguments.
