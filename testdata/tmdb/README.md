# TMDB test data

`expected.json` holds what Kotlin's `TmdbProvider` and `MetadataService` do against a fake TMDB (rust/MIGRATION.md, Phase 3). Each scenario has credentials, a naming strategy, how many requests in a row may get no answer, and a few calls of the provider or the service. For each call the file records:

- the call and its arguments;
- every request it sent (path, parameters, `Authorization` header, request timeout) and the answer the fake TMDB gave: a response (status, headers, body), or a timeout or connection error with its message;
- every wait before a retry, rounded down to the second (Ktor adds up to a second at random);
- the result, or the error's class and message;
- the lines it logged (verbose).

The fake TMDB picks its answers at random from a fixed seed, mostly good bodies, with outages, rate limits or quirks (bodies with a key missing, or a null or a list in place of a value, odd Retry-After values, a JSON subtype) in some scenarios. The Rust test gives the same answers in the same order and checks that Rust sends the same requests, waits as long, and returns and logs the same, but for the text of an error about a JSON body, which each words its own way.

The Kotlin test `TmdbExportTest` writes the file. It fails when the file differs from what Kotlin gives now, and rewrites it: check the change with `git diff`. The Rust test is `rust/tests/tmdb_parity.rs`.

To run the export, force Gradle, which doesn't see a change in `testdata/`:

```powershell
./gradlew windowsTest --tests "io.github.hospes.plexify.parity.TmdbExportTest" --rerun
```

On Linux, use `./gradlew linuxX64Test` with the same arguments.
