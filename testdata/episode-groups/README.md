# Episode group test data

`expected.json` holds what Kotlin's `EpisodeGroupMapper` makes of generated episode groups and lookups (season, episode, whether the provider has the season), with the inputs (rust/MIGRATION.md, Phase 2). A found episode names its group and part by their index.

The Kotlin test `EpisodeGroupExportTest` writes it from a fixed random seed. The test fails when the file differs from what Kotlin gives now, and rewrites it: check the change with `git diff`. The Rust test is `rust/tests/episode_group_parity.rs`.

To run the export, force Gradle, which doesn't see a change in `testdata/`:

```powershell
./gradlew windowsTest --tests "io.github.hospes.plexify.parity.EpisodeGroupExportTest" --rerun
```

On Linux, use `./gradlew linuxX64Test` with the same arguments.
