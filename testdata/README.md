# Recorded test data

What Plexify 0.6.8 did with thousands of inputs: the last version written in Kotlin, recorded before that code was removed. The tests in `tests/` run the same inputs and compare, so an existing library keeps its paths. An input's result is in the file itself, next to the input.

| Folder | What it holds | Test |
|---|---|---|
| `parser/` | File names with their folders, and what the parser reads in each. Most are the names of the old parser tests; the edge cases (other scripts, odd spacing, combining marks) say `why` they are there | `parser_parity.rs` |
| `episode-groups/` | Generated episode groups and lookups, and the episode found. It names its group and part by their index | `episode_group_parity.rs` |
| `matching/` | Title similarity, year scores, score formatting, how a year is read (`toIntOrNull`), and rankings of generated search results. Numbers are written as the hex of their bits, so they are compared exactly | `matching_parity.rs` |
| `naming/` | The naming templates, which titles are named by their ID, and the paths of generated movies and episodes. A path is its segments (folders, then the file), or the error message | `naming_parity.rs` |
| `files/` | The order of names in a folder, which decides which of two files keeps a target: the whole list sorted, and 3,000 random pairs | `files_parity.rs` |
| `tmdb/` | Calls to the TMDB client against a fake TMDB: each request it sent and the answer it got, every wait before a retry (rounded down to the second), the result or error, and the lines it logged | `tmdb_parity.rs` |
| `corpus/` | Real release names through the whole pipeline in test mode. `tmdb.json` holds the fake TMDB's answers by request, and the requests it answers with a 404 on purpose; any other request fails the test. `runs.json` holds each run: its names and template, everything it printed, every request in order, its counts, and where each file went | `corpus_parity.rs` |
| `transcripts/` | Everything the processor prints for a scenario, concise and verbose, with the run's counts. The scenarios themselves are in the test | `transcripts.rs` |
| `cli/` | `cases.json`: command lines, with the environment variables they add. A `raw` case is a Windows command line as it is typed; `os` names the only system a case runs on. `recorded.json`: the exit status and output of each. `files/`: files whose names the wildcards match; their contents don't matter | `cli_parity.rs` |

In printed lines, the temporary folders are `<source>` and `<library>`.

## Changing a case

The program that recorded these files is gone, so they aren't written again. A deliberate change of behavior edits the results it changes by hand: run the test, check each case it names, and take over the new result. Give the reason in the PR: a changed path or match means that existing libraries change.

For new behavior, write an ordinary Rust test instead of adding a case here. In `parser/`, don't use the years 2028 to 2031: whether they count as release years changes with the clock.
