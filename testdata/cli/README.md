# Command-line test data

What the Kotlin binary prints for a set of command lines (rust/MIGRATION.md, Phase 6). `App` reads its options in a Kotlin object that also runs the command, so a Kotlin test can't read them without reaching TMDB. These cases come from the binary itself instead.

- `cases.json`: the command lines. Each has a name, its arguments, the environment variables it adds (`env`), and `os` when only one system reads it that way (an argument file that is a folder, or one with a Ctrl-Z). A `raw` case is a Windows command line as it is typed instead of a list of arguments: the C runtime splits it and expands wildcards in it.
- `kotlin.json`: written by `record.py`. The binary's version, and for each case its exit status and what it printed on each stream, with LF line breaks (on Windows it wrote CRLF, which `record.py` checks).
- `files/`: the argument files the cases read (`@../testdata/cli/files/…`), kept byte for byte (see `.gitattributes`).

`rust/tests/cli_parity.rs` runs each case through the Rust command, in `rust/` as the recording did, with the recorded version and a fake TMDB that accepts only the test build's built-in key. The sources don't exist, so a run asks TMDB nothing but the credential check. A raw case runs the built Rust binary itself, on Windows only; each is a usage error, so it needs no TMDB.

## Adding a case and recording again

1. Add the case to `cases.json`.
2. Build the Kotlin binary on Windows, with a built-in TMDB key: `./gradlew linkReleaseExecutableWindows`. `record.py` stops when a run gets no answer from TMDB; a binary without a key fails each run's credential check, which shows in `kotlin.json` as a changed output.
3. From the repository root: `python testdata/cli/record.py build/bin/windows/releaseExecutable/plexify.exe`. It needs the network: a case that gets past the command line checks the credentials with TMDB.

To compare the two binaries directly, record the Rust one into another file and compare it with `kotlin.json`:

```powershell
python testdata/cli/record.py rust/target/release/plexify.exe rust-cli.json
```

The versions differ (Rust's comes from `git describe`), so replace each with a placeholder first. A case whose line prints the version before a tab still differs, since the version's length moves the tab.
