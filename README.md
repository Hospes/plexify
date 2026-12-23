# Plexify

[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://opensource.org/licenses/MIT)
[![Rust](https://img.shields.io/badge/Rust-stable-orange.svg?logo=rust)](https://www.rust-lang.org/)
[![CI](https://github.com/Hospes/plexify/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Hospes/plexify/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/Hospes/plexify)](https://github.com/Hospes/plexify/releases/latest)

Plexify is a command-line tool that turns a folder of downloaded movies and TV episodes into a clean library for **Plex** or **Jellyfin**. It reads each filename, looks the title up on [TMDB](https://www.themoviedb.org/), and hardlinks or moves the file into a properly named folder.

It is a single native executable for Linux (x64, arm64) and Windows. It needs no runtime or other libraries.

```text
downloads/                                        library/
├── The.Matrix.1999.1080p.BluRay.x264-YTS.mkv     ├── The Matrix (1999) [tmdbid-603]/
└── Breaking Bad S01/                       ──►   │   └── The Matrix (1999) [tmdbid-603] - [1080p] [BluRay] [YTS].mkv
    └── Breaking.Bad.S01E01.Pilot.1080p.mkv       └── Breaking Bad (2008) [tmdbid-1396]/
                                                      └── Season 01/
                                                          └── Breaking Bad (2008) - S01E01 - Pilot - [1080p].mkv
```

## ✨ Features

-   **Movies and TV episodes**: Processes single files or whole directory trees, and tells movies from episodes by the filename.
-   **Robust filename parsing**: Extracts title, year, season and episode, plus resolution, source, HDR format and edition, from scene-style (`S01E01`, `1x01`), underscore-separated, fansub (`[Group] Show - 01`) and bracket-numbered (`Show [01]`) names, including multi-episode files.
-   **TMDB matching with scoring**: Candidates are scored by title similarity and year. Weak matches are skipped, never guessed.
-   **Alias-aware matching**: Releases named with an original-language or alternative title (e.g. the romaji *Hametsu no Oukoku* for *The Kingdoms of Ruin*) still match, and the library uses the canonical title.
-   **Same-titled shows**: If the best-matching show doesn't have the release's season (say, *Being Human* US when the release is the UK original), other shows with the same title are tried.
-   **Anime numbering**: Releases that split a season TMDB keeps whole (*Gate* as two 12-episode seasons) are mapped through TMDB's episode groups, absolute numbers (*One Piece* `1071`) through TMDB's absolute order, and arc releases without a season number (*Kimetsu no Yaiba - Hashira Geiko-hen*) through TMDB's season titles. Files always get TMDB's own numbering.
-   **Manual overrides**: Force the title, year, season or an episode offset (`-t`, `-y`, `-s`, `--episode-offset`) when a release is too cryptic to parse.
-   **Plex or Jellyfin naming**: Names follow each server's naming conventions, with the TMDB ID (Jellyfin) or IMDb ID (Plex) in the folder names.
-   **Hardlink or move**: Hardlinks (the default) keep the original in place for seeding, at no extra disk space.
-   **Safe to re-run**: Existing files in the library are never deleted or overwritten unless you pass `--overwrite`, and Plexify recognizes the names it writes itself, IDs included, so running it over an existing library leaves files that are already in place alone.
-   **Dry run**: `--test` lists every folder and file it would create, without touching a single file.
-   **Readable output**: One line per file showing where it goes in the library, and a final summary. `--verbose` shows the whole pipeline: parsing, cache, TMDB calls and match scores.
-   **Fast on whole seasons**: Show and season lookups are cached per run, so a season of episodes costs about as many TMDB requests as one episode: the show is searched once and the season fetched once.
-   **Long paths on Windows**: Paths of 260 characters or more work without changing any system setting.

## 🚀 Getting Started

### 1. Install

Download the archive for your platform from the [latest release](https://github.com/Hospes/plexify/releases/latest):

| Platform     | Archive                                  |
| ------------ | ---------------------------------------- |
| Linux x64    | `plexify-<version>-linux-x64.tar.gz`     |
| Linux arm64  | `plexify-<version>-linux-arm64.tar.gz`   |
| Windows x64  | `plexify-<version>-windows-x64.zip`      |

On Linux, for example (replace the version with the latest one):

```bash
VERSION=0.3.0
curl -LO "https://github.com/Hospes/plexify/releases/download/$VERSION/plexify-$VERSION-linux-x64.tar.gz"
tar -xzf "plexify-$VERSION-linux-x64.tar.gz"
sudo install plexify /usr/local/bin/
```

On Windows, extract `plexify.exe` from the zip into a folder on your `PATH`.

Check that it works:

```bash
plexify --version
```

### 2. Preview, then organize

Always start with a dry run. `--test` matches every file and lists the folders and files it would create, without creating, moving or linking anything:

```text
$ plexify --test "/data/downloads" "/data/media"
Plexify 0.4.0 | mode: HARDLINK | template: Jellyfin | destination: /data/media
!!! RUNNING IN TEST MODE (DRY RUN) - NO FILES WILL BE MODIFIED !!!
---
Processing directory: /data/downloads (3 media files)
  Matched show: Breaking Bad (2008) [tmdbid-1396]
  ✓ Breaking.Bad.S01E01.1080p.BluRay.x264.mkv → Breaking Bad (2008) [tmdbid-1396]/Season 01/Breaking Bad (2008) - S01E01 - Pilot - [1080p] [BluRay].mkv
  ✓ Breaking.Bad.S01E02.1080p.BluRay.x264.mkv → Breaking Bad (2008) [tmdbid-1396]/Season 01/Breaking Bad (2008) - S01E02 - Cat's in the Bag... - [1080p] [BluRay].mkv
  ✓ Inception.2010.1080p.BluRay.x264.mkv → Inception (2010) [tmdbid-27205]/Inception (2010) [tmdbid-27205] - [1080p] [BluRay].mkv
---
Done: 3 organized, 0 skipped, 0 failed.
```

When the result looks right, run the same command without `--test`. A real run prints the same lines. A file that is skipped or fails gets a `=` or `✗` line with the reason (see [Troubleshooting](#-troubleshooting)).

> **Important:** By default Plexify creates **hardlinks**, which only work when the source and the destination are on the **same drive or partition**. See [File operations](#-file-operations).

### 3. (Recommended) Use your own TMDB key

Release binaries include a TMDB key, so Plexify works out of the box. That key is shared by every user, so it can hit TMDB's rate limit or be revoked. If you organize large libraries, or Plexify reports that TMDB rejected the built-in key, get your own. It's free:

1.  Create a TMDB account and request an API key at [themoviedb.org/settings/api](https://www.themoviedb.org/settings/api).
2.  Copy the **API Read Access Token** (or the shorter **API Key**).
3.  Set it in your environment:

    ```bash
    export TMDB_API_ACCESS_TOKEN="your_read_access_token"
    ```

    On Windows (PowerShell): `setx TMDB_API_ACCESS_TOKEN "your_read_access_token"`, then open a new terminal.

Plexify uses the first credentials it finds, in this order:

1.  `--tmdb-access-token` / `--tmdb-api-key` on the command line
2.  The `TMDB_API_ACCESS_TOKEN` / `TMDB_API_KEY` environment variables
3.  The key built into the binary

Either credential works on its own; when both are given, the access token is used. Your own credentials are never mixed with the built-in key.

TMDB is Plexify's only metadata source, so it checks the credentials once at the start of each run. If they are missing (a build from source without a key) or TMDB rejects them, it stops with instructions before touching any file.

## 🖥️ Usage

```bash
plexify [OPTIONS] <source>... <destination>
```

-   `<source>...`: One or more files or directories to organize. Directories are searched recursively.
-   `<destination>`: The root folder of your library. Folders are created as needed.

Quote paths that contain spaces. On Windows, leave off the trailing backslash (`"D:\Media"`, not `"D:\Media\"`): a backslash before the closing quote escapes the quote.

### Options

| Option                      | Alias | Description                                                                                                         | Default    |
| --------------------------- | ----- | ------------------------------------------------------------------------------------------------------------------- | ---------- |
| `--mode <MODE>`             | `-m`  | `HARDLINK` or `MOVE` (case-insensitive). See [File operations](#-file-operations).                                  | `HARDLINK` |
| `--overwrite`               | `-o`  | Replace a different file already at the target path instead of skipping it. See [Existing files at the target](#existing-files-at-the-target). | off |
| `--test`                    |       | Dry run: match every file and list the target paths without touching any files.                                     | off        |
| `--verbose`                 |       | Show the detailed pipeline log (parsing, cache, TMDB calls, match scores).                                          | off        |
| `--template-jellyfin`       | `-tj` | Name files for Jellyfin.                                                                                            | ✓          |
| `--template-plex`           | `-tp` | Name files for Plex.                                                                                                |            |
| `--title <TITLE>`           | `-t`  | Use this title instead of the one parsed from filenames, and search it even where the path names an ID.             |            |
| `--year <YYYY>`             | `-y`  | Use this year. Acts as a strict filter: candidates from any other year are rejected. The title is searched even where the path names an ID. |            |
| `--season <N>`              | `-s`  | Use this season number for every episode (ignored for movies).                                                     |            |
| `--episode-offset <N>`      |       | Add N to every parsed episode number (negative subtracts). With `-s`, places a split season: S2E01 → S01E13.       |            |
| `--tmdb-access-token <T>`   |       | Your TMDB API Read Access Token (preferred over `--tmdb-api-key`). Env: `TMDB_API_ACCESS_TOKEN`.                    | built-in   |
| `--tmdb-api-key <KEY>`      |       | Your TMDB API key (v3). Env: `TMDB_API_KEY`.                                                                        | built-in   |
| `--version`                 | `-v`  | Show the version and exit.                                                                                          |            |
| `--help`                    | `-h`  | Show the help and exit.                                                                                             |            |

The template options are mutually exclusive.

> **Note:** `--title`, `--year`, `--season` and `--episode-offset` apply to **every file in the run**. Use them when pointing Plexify at one movie or at one season of a show, not at a mixed downloads folder.

### Exit status

| Status | Meaning                                                                                                                                                  |
| ------ | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `0`    | Every file was organized or skipped.                                                                                                                     |
| `1`    | At least one file or source failed (counted as `failed` in the summary), or the run couldn't start: invalid arguments, missing or rejected TMDB credentials, or TMDB unreachable. |

A file fails when looking it up on TMDB or placing it in the library ran into an error. A source fails when it doesn't exist or is neither a file nor a directory, and anything Plexify can't read fails too: a source, or any file or folder inside one, not only videos (a subtitle, or a folder you have no permission to read). Skipped files don't fail the run: no confident match, a target that already exists, a file already in the library. `--test` runs follow the same rule. Scripts, cron jobs and Sonarr/Radarr custom scripts can check the status to catch failed runs.

### Examples

**Organize a downloads folder with hardlinks and Jellyfin naming (the defaults):**

```bash
plexify "/data/downloads" "/data/media"
```

**Move a single movie into a Plex library:**

```bash
plexify --mode MOVE --template-plex "/data/downloads/The.Matrix.1999.mkv" "/data/media/Movies"
```

**Process several sources at once:**

```bash
plexify "/data/torrents/movies" "/data/torrents/shows" "/data/media"
```

**Rescue a cryptic release with overrides (preview first):**
The season folder is just named `2`, and the filenames don't carry the show's name:

```bash
plexify --test -t "The Kingdoms of Ruin" -s 2 "/data/anime/SomeShow/2" "/data/media/Anime"
```

**Pin a remake to the right year:**
A remake often shares its title with the original; `--year` rejects candidates from any other year:

```bash
plexify -y 2011 "/data/downloads/The.Thing.1080p.mkv" "/data/media/Movies"
```

**Place a split-cour anime season:**
TMDB lists *Gate* as one 24-episode season, while releases ship it as two 12-episode seasons. Plexify normally resolves this on its own through TMDB's episode groups (`Gate S2 [01]` becomes `S01E13`). If the show has no matching episode group, place the season yourself:

```bash
plexify -s 1 --episode-offset 12 "/data/anime/Gate S2" "/data/media/Anime"
```

## 📂 What Plexify Recognizes

### Files

Only video files are processed: `mkv`, `mp4`, `avi`, `mov`, `wmv`, `m4v`, `mpg`, `mpeg`, `flv`. Other files, such as subtitles (`.srt`, `.ass`), `.nfo` files and artwork, are ignored and stay where they are.

### Filename patterns

A file is treated as a **TV episode** when its name matches one of these forms (checked in this order), and as a **movie** otherwise:

| Form                                                     | Example                                                                 | Season comes from |
| -------------------------------------------------------- | ----------------------------------------------------------------------- | ----------------- |
| `SxxEyy` (up to 4 digits each, optional `v2`)            | `Breaking.Bad.S01E01.720p.mkv`, `Show.S01.E01.mkv`, `Show S01E05v2 [1080p].mkv`, `One.Piece.S01E1071.mkv` | the name |
| Multi-episode `SxxEyy`                                   | `Show.S01E01E02.mkv`, `Show.S01E01-E02.mkv`, `Show.S01E01-02.mkv`       | the name          |
| `NxNN`                                                   | `Friends.1x01.mkv`, `Friends - 02x24 - Title.mkv`, `Friends.10x17-18.mkv` | the name        |
| Fansub `Show - NN` (optional `v2`, absolute numbers)     | `[SubsPlease] Sousou no Frieren - 01 (1080p) [ABCD1234].mkv`, `Show - 01v2.mkv`, `[SubsPlease] One Piece - 1071 (1080p).mkv` | `S2` / `Season 2` / `2nd Season` closing the title, else the parent folder |
| `Season N` / `SN` + `[NN]`                               | `Tsue_to_Tsurugi_no_Wistoria_Season_2_[01]_[HEVC].mkv`, `Gate_S2_[12].mkv` | the name       |
| `[NN]` (square brackets only)                            | `Dungeon.Meshi.[13].[1080p].mkv`                                        | the parent folder (`Season 2`, `S02`, `Show.S2`; not the "s" closing `(Episodes 13-24)`) |

-   A name that starts with the episode (`S01E01 - Pilot.mkv`) has no show title; set it with `-t`.
-   **A movie numbered in its collection**: `[02] The Bourne Supremacy (2004).mkv`, with the number first and then a title and a year in round brackets, is matched as a movie. An episode can be named the same way (`[12] Overlord (2015).mkv`), so the movie must be a sure match: a similar title, a fitting year, and no show that fits the name as well. Otherwise the file is skipped with a hint. Such a name is read as an episode when `-t`, `-s` or `--episode-offset` is set, and in a season folder.
-   When no season is found, Season 1 is assumed (with a warning); use `-s` to set it. Two exceptions, both looked up on TMDB:
    -   An episode number past the end of that season is placed through the show's TMDB episode groups (split-cour releases) or its absolute order (*One Piece* `1071`).
    -   An anime arc release (`Kimetsu no Yaiba - Hashira Geiko-hen [01]`) takes the season whose TMDB title matches the arc. If TMDB has no such season title, the file is skipped with a hint to use `-s`, instead of overwriting Season 1.
-   A leading release-group tag such as `[SubsPlease]` or `[Erai-raws]` is not part of an episode's title; it becomes the release group, the last tag of the name. Trailing tags like `(1080p)` and CRC checksums like `[ABCD1234]` are ignored.
-   A year closing a scene show name (`Doctor.Who.2005.S01E01.mkv`) is the show's year, which tells remakes apart (*Doctor Who* from 2005, not 1963). When no show from that year matches, the year is tried as part of the title instead (`Space.1999.S01E01.mkv` is *Space: 1999*).
-   A multi-episode file is named with its range, `Show (2008) - S01E01-E02 - Pilot & Cat's in the Bag.mkv`, the form Plex and Jellyfin read as several episodes. When the episodes after the first aren't the next ones on TMDB (the range runs past the season, or TMDB merges them into one), the file is filed as its first episode with a warning.
-   For movies, the year is taken from brackets when present (`Title (2024)`), otherwise from the last year before the technical tags, so `2001.A.Space.Odyssey.1968.mkv` is matched as *2001: A Space Odyssey (1968)*. The title ends at the year, so a word before it is part of the title even when it is also a tag (`Internal.Affairs.1990.1080p.mkv`), and anything after it is not (`Avatar (2009) Extended Collector's Edition.mkv`, Plex's `{edition-Final Cut}`). With no year, the title ends at the first technical tag.
-   A leading release group (`[Judas] Suzume (2022).mkv`) is not part of a movie's title either, unless nothing else is left: `[REC] (2007).mkv` is *[REC]*.
-   Names Plexify writes itself (`Show (2015) - S01E13 - Title - [720p].mkv`, `Movie (2010) [tmdbid-27205].mkv`) parse back to the same media and tags, the release group closing the tag list included, so a library can be re-run. ID tags like `[tmdbid-603]`, `[imdbid-tt0133093]`, `{imdb-tt0133093}`, `{tmdb-603}` or `[tmdbid=603]` are never treated as part of the title: they pick the match (next point).
-   **An ID in the path picks the match.** A TMDB or IMDb ID tag in the file name, or in the folder of the movie or show it names, is looked up on TMDB instead of searching the title. For an episode, that folder is the show folder above its season folder (`Breaking Bad (2008) [tmdbid-1396]/Season 01/…`). So a run over the library keeps each file with the movie or show it was filed under, even when its cleaned title no longer tells it from another: `hack (2002) [tmdbid-8864]` stays the anime *.hack*, not CBS's *Hack* (2002). A title Plexify named by its ID (`tmdb-1721501 (2026)`, see [How names are built](#how-names-are-built)) is looked up the same way, if TMDB's title for that ID is still one Plexify names by its ID; a release titled `tmdb-123` is searched by its title. The name decides between movie and show: a name with an episode in it looks up a show. The tag nearest the file wins, and a TMDB tag wins over an IMDb one; TVDB tags are ignored. A release in your downloads that carries such a tag is matched by it too.
    -   A folder's tag counts only for files that name the same title as the folder (tags and year aside), as Plexify's, Radarr's and Sonarr's names do: `El Camino A Breaking Bad Movie.mkv` in `Breaking Bad (2008) [tmdbid-1396]` is searched by its own title. TMDB numbers movies and shows separately, so the show's number names some unrelated movie.
    -   The record the ID names must also pass for a search result for the title in the name: one of its titles (alternative titles included) resembles it, and its year doesn't contradict the name's. Otherwise the tag is ignored with a warning and the title is searched. An arc release (`Kimetsu no Yaiba Yuukaku-hen [tmdbid-85937]`) still takes the season its title names.
    -   The title is also searched when TMDB has no movie or show with that ID (any more), and whenever `-t` or `-y` is set.
-   In an episode name with a title after the episode (`Show (2010) - S01E01 - Pilot`), the tags come from the whole name, as Sonarr writes them (`… - Pilot WEBDL-1080p.mkv`), except the edition: *The Final Cut* is as likely an episode title. In Plexify's own names, which end in the ` - [1080p] [BluRay]` suffix, only that suffix counts.

### Technical tags

These tags are picked up from the filename and go at the end of the file name, as in ` - [1080p] [BluRay]`:

| Tag        | Recognized values                                                                                       |
| ---------- | ------------------------------------------------------------------------------------------------------- |
| Resolution | `480p`, `720p`, `1080p`, `2160p`, `4K`                                                                  |
| Source     | `BluRay`, `Blu-ray`, `BDRip`, `BRRip`, `DVD`, `DVDRip`, `WEB-DL`, `WEBDL`, `WEBRip`, `WEB-Rip`, `WEB-DLRip`, `HDTV`, `HDRip` |
| HDR        | `HDR10+`, `HDR10`, `HDR`, `DV`, `DoVi`, `HLG`, `SDR`                                                    |
| Edition    | `Unrated`, `Extended`, `Limited`, `Theatrical`, `Remastered`, `Redux`, `IMAX`, `Director's Cut`, `Special Edition`, `Anniversary Edition`, `Final Cut` |

The release group, when the filename has one, closes the list: ` - [1080p] [BluRay] [YTS]`.

Tags keep the spelling used in the filename (`BluRay` stays `BluRay`), except HDR formats and editions, which are normalized.

## 📁 File Operations

| Mode                   | What happens                                                                                                             |
| ---------------------- | ------------------------------------------------------------------------------------------------------------------------ |
| `HARDLINK` (default)   | Creates a second name for the same data. The original stays where it is (keep seeding), and no extra disk space is used. |
| `MOVE`                 | Renames the file into the library. The original disappears from the source folder.                                       |

-   **Both modes need the source and destination on the same filesystem** (same drive, partition or volume). Plexify never copies data. Before placing a file, it checks that the file's folder and the library are on the same volume; if they aren't, the file fails with `Can't hardlink to another volume` or `Can't move to another volume`, before anything is created in the library. `--test` runs the same check, so a dry run shows these failures too. For a symlinked source, the volume of the file it points at counts in `HARDLINK` mode, and that of the symlink itself in `MOVE` mode (see [Symlinked sources](#symlinked-sources)). In Docker, source and destination must come from the same mounted volume: two mounts from one file system (`-v /data/downloads:/downloads -v /data/media:/media`) count as one volume for the check and `--test`, but Linux can't hardlink or move between two mounts, so only the real run fails, with *"Hardlink failed: Cross-device link (os error 18)"* (or *"Can't move '…' to '…': Cross-device link (os error 18)"* with `--mode MOVE`). Mount their common parent once (`-v /data:/data`) instead.
-   **Network paths** are compared by the volume the server reports. Two paths through the same share work like local ones, and a share and a local path on different disks are caught by the check. A share and a local path to the *same* disk (`\\nas\media` and `D:\media`, run on the NAS itself) count as one volume, but Windows can't hardlink or move between them: only the real run fails, with *"Hardlink failed: The system cannot move the file to a different disk drive"*. Use the same kind of path for both.
-   On Windows, hardlinks require an NTFS volume.

### Existing files at the target

By default, Plexify never deletes or overwrites a file that is already at the target path, in either mode. All three cases below count as *skipped* in the summary, and `--test` reports them the same way:

-   **The target is the file itself.** The source already sits at its target (for example, when you run Plexify over an existing library), or the target is a hardlink to the source (or to the file a symlinked source points at). The file is left alone: `= Movie.mkv — already in the library: <path>`.
-   **A different file is at the target.** Both files are left alone: `✗ Movie.mkv — target already exists: <path>`. To replace it, run again with `--overwrite` (`-o`), or delete or rename the existing file yourself.
-   **An earlier file of the same run has the target.** Two sources can get the same name, for example a release and its `REPACK` (the [technical tags](#technical-tags) in a name hold only resolution, source, HDR, edition and release group). The first one processed keeps the target, and the later one is left alone: `✗ Movie.REPACK.mkv — same target as Movie.mkv earlier in this run: <path>`. Files are processed in name order (see *How It Works* below), so of two files in one folder, the one whose name sorts first wins, on every platform and file system. This also applies to a file that was already in place. To keep the later file instead, organize it on its own in a separate run with `--overwrite`.

With `--overwrite`, a different file at the target is replaced and counted as *organized*: `✓ Movie.mkv → Movie (2010)/Movie (2010).mkv (replaced existing file)`. In `HARDLINK` mode the new link is created under a temporary name (`.plexify-<8 hex digits>.tmp`) first and then renamed over the old file, so the old file stays if linking fails. If Plexify is killed between those two steps, the temporary file is left next to the old one; the next run that writes to that folder deletes it. Replacing only removes the library's name for the old file: if it is also hardlinked elsewhere (an old download folder, say), that copy stays on disk. `--overwrite` never applies to the other two cases: a file that already is its own target, or one this run already placed, is always left alone.

### Symlinked sources

A source file can be a symbolic link (pointing at a download in another folder or on a mount, say):

-   **`HARDLINK`**: the library gets a hardlink to the file the symlink points at, not to the symlink itself, so it keeps working however the symlink was written. The symlink is left alone. The file it points at must be on the same volume as the library.
-   **`MOVE`**: the symlink itself is moved into the library, the way a library made of symlinks (e.g. to a cloud or debrid mount) expects; the file it points at is not touched. Plexify first moves it under a temporary name next to its target (`.plexify-link-<8 hex digits>.tmp`) and checks that it still leads to the same file. A relative symlink usually doesn't from its new folder: the move is then undone and reported as failed (`… won't resolve from the library`). Use `HARDLINK` mode for those, or recreate them as absolute links. If moving the symlink back fails too (its source folder was made read-only in the meantime, say), it stays under the temporary name and the error says where: `Moving the symlink back to '<source>' failed (…), so it is at '<temporary>': move it back by hand.`, followed by why it was moved back. Plexify never deletes these names, so the symlink isn't lost, and neither is one left there by a run killed in the middle of a move. Versions before 0.6.1 used `.plexify-<8 hex digits>.tmp` for these too; a symlink left under that name is kept as well.

A folder in the source can be a symbolic link too (or, on Windows, a junction or `mklink /D` link): Plexify follows it, so a source folder can gather downloads from several disks or mounts. Within one source folder, each folder is walked once, however many paths lead to it. A link to a folder already walked in this source folder is skipped with a warning, `Warning: Skipping <link>: it leads to <folder>, already walked`: a link back to one of its own parent folders, which would otherwise repeat the folder until the system gives up, or a second link to the same folder. Of two paths to one folder, the one that comes first in name order (see *How It Works*) is used, so its files are processed once, under that path.

A broken (dangling) symlink is one whose target doesn't exist or can't be reached, say into a mount that isn't mounted or a network share that is offline. In a source folder, each one is reported with its path and `(broken symlink: its target doesn't exist or can't be reached)`, and counted like any other path Plexify can't read; this applies to every broken symlink in the folder, not only to video files. A source given on the command line that is itself a broken symlink is an error and counts as failed. A broken symlink already at a target counts as a different file there: it is left alone (`target already exists`), and replaced only with `--overwrite`.

## 📝 Naming

### Built-in templates

**Jellyfin** (default):

```text
The Matrix (1999) [tmdbid-603]/The Matrix (1999) [tmdbid-603] - [1080p] [BluRay].mkv
Breaking Bad (2008) [tmdbid-1396]/Season 01/Breaking Bad (2008) - S01E01 - Pilot - [1080p].mkv
```

**Plex** (`-tp`):

```text
The Matrix (1999) {imdb-tt0133093}/The Matrix (1999) - [1080p] [BluRay].mkv
Breaking Bad (2008) {imdb-tt0903747}/Season 01/Breaking Bad (2008) - S01E01 - Pilot - [1080p].mkv
```

The tags end with the release group when the filename has one, so `The.Matrix.1999.1080p.BluRay.x264-YTS.mkv` becomes `The Matrix (1999) [tmdbid-603] - [1080p] [BluRay] [YTS].mkv`. Both name a multi-episode file with its range: `Breaking Bad (2008) - S01E01-E02 - Pilot & Cat's in the Bag... - [1080p].mkv`. When TMDB has no year for a title, the `(year)` part is left out. A name too long for the file system is shortened (see [How names are built](#how-names-are-built)).

The Plex template tags folders with IMDb IDs in `{imdb-…}` form, the curly-brace form Plex documents for IDs. Plexify looks them up on TMDB for each matched movie or show (one extra request per title, not per file). When TMDB has no IMDb ID, the `{imdb-…}` tag is left out. When the lookup itself fails (it timed out, TMDB answered with an HTTP error, or stopped answering), the file fails and counts as failed, and the next file of that title looks the ID up again: named without the tag, it would land in a folder apart from the one every other run files the title in.

> **Libraries made by 0.6.2 or earlier:** those versions filed the title without its tag when the IMDb lookup failed, and so did every later file of that title in the run. The next run then filed new files into the tagged folder, so such a title has two folders side by side, like `Breaking Bad (2008)` and `Breaking Bad (2008) {imdb-tt0903747}`. Look for a folder without the tag that has a tagged twin of the same title and year, and check that both hold the same title (the same episode titles). Then run Plexify over the untagged folder into the library, with the Plex template and `--mode MOVE` (`plexify -tp --mode MOVE "<library>/Breaking Bad (2008)" "<library>"`, with `--test` first). Files the tagged folder lacks move there. A file already there under the same name is skipped and left behind: as `already in the library` it is the same file (in the default `HARDLINK` mode, a link to the same download), and as `target already exists` it is another copy of that episode, so keep the one you want. Move what's left that you want (subtitles, artwork: Plexify only moves videos) into the tagged folder by hand, then delete the untagged one. Moving the folder's contents across yourself instead runs into the same names, since file names carry no tag. A folder without the tag and with no tagged twin is usually a title TMDB has no IMDb ID for, and stays as it is.

> **Upgrading from 0.5.1 or earlier:** those versions tagged Plex folders `[imdbid-tt…]`. Run into a Plex library made by them, including with new downloads, this version files titles you already have into a new `{imdb-tt…}` folder beside the old one: a new episode of a show lands in a second show folder, and re-running over the library makes Plex list a title twice (in the default `HARDLINK` mode the old folder keeps its link). Migrate before your next run: rename the old folders (`[imdbid-tt…]` → `{imdb-tt…}`), or run Plexify over the library itself with `--mode MOVE` (the library as both source and destination), then move what's left in the old folders (subtitles, artwork: Plexify only moves videos) and delete them.

### How names are built

-   **Title:** the title from TMDB, made safe for file names while keeping words apart: `/` or `\` between two words becomes `-` (`Fate/Zero` → `Fate-Zero`, `.hack//SIGN` → `hack-SIGN`, see Trimming); `:`, `|`, control characters and a `/` or `\` with a space beside it become a space (`Re:ZERO` → `Re ZERO`); `" < > ? *` are dropped. Episode titles are cleaned the same way (`Part 1/2` → `Part 1-2`), and a multi-episode file joins its titles with ` & `.
-   **Titles with nothing usable:** a movie or show title with nothing left once cleaned and trimmed (`?`, `//`, `...`) is named by its TMDB ID instead (`tmdb-1721501 (2026) [tmdbid-1721501]`), or by its IMDb ID without one; with neither, the file fails. A run over the library reads such a name back as that ID (see [Filename patterns](#filename-patterns)).
-   **Year:** the release year of a movie, or the first-air year of a show. When TMDB has none, the `(year)` part is left out.
-   **Technical tags:** the resolution, source, HDR format and edition found in the filename (see [Technical tags](#technical-tags)), then the release group (`[SubsPlease] …`, `…x265-FLUX`), as a ` - [2160p] [BluRay] [HDR10] [FLUX]` suffix. Without any, there is no suffix.
-   **Trimming:** repeated spaces are collapsed, and leading and trailing spaces are trimmed from every folder and file name. Trailing dots are trimmed too: Windows can't keep them, and they are trimmed on Linux as well, so a library gets the same names on both. Only a name that ends in the dot changes: with no year and no IMDb ID, Plex puts `S.W.A.T.` in the folder `S.W.A.T`, while `S.W.A.T. (2017) {imdb-…}` keeps its dots. Leading dots are trimmed as well: a name that starts with a dot is hidden on Linux and macOS, and Plex and Jellyfin skip hidden folders and files, so `.hack//SIGN` gets the folder `hack-SIGN (2002) […]` and `...And Justice for All` the folder `And Justice for All (1979) […]`. Dots inside a name, including at the start of an episode title, stay. Versions up to 0.6.0 kept the leading dot, so a library made by them may have such hidden folders (`ls -A`, or `find <library> -maxdepth 1 -name '.*'`, lists them): running Plexify over the library itself, or again over the original downloads, files them into the new folder and leaves the hidden one. In the default `HARDLINK` mode it keeps its links; with `--mode MOVE` it keeps only the files Plexify doesn't organize, such as subtitles and artwork: move the ones you want into the new folder, then delete the hidden folder. On Windows, which doesn't hide such names, Plex may have shown the old folder, and lists the title twice until you delete it.
-   **Long names:** a folder or file name is at most 255 bytes in UTF-8, the limit on Linux (it also fits Windows' limit of 255 characters). A longer name is shortened, usually a multi-episode file with many titles: the episode title is cut first, at a word and marked with `…`, then the title, so the season and episode, the technical tags and the extension stay. Only a name that still doesn't fit loses its release group tag. Letters outside the Latin alphabet take 2 or 3 bytes each, so such titles are cut sooner.

## ⚙️ How It Works

Plexify goes through the source folder one file at a time, in name order: each folder's entries are sorted ignoring case, with numbers compared by value (`E2` before `E10`), and a subfolder is entered where its name sorts. The order is the same on Linux and Windows and on every file system, so a rerun processes the same files in the same order. It matters when files compete: for the same target (the first one keeps it), and for a season's show (the first file of a season places it).

Every file goes through the same pipeline:

1.  **Parse:** The filename (and, for the season, its parent folder) is broken down into title, year, season, episode and technical tags, and the folders for an ID tag. Overrides from the command line are applied on top.
2.  **Search:** When the path names a TMDB or IMDb ID, that movie or show is looked up on TMDB instead, and is the match if it passes the next step for the title in the name (see [Filename patterns](#filename-patterns)). Otherwise, including when TMDB has no such record or it doesn't pass, TMDB is searched for the title. When a result doesn't resemble the parsed title by its display or original title, its alternative titles are fetched too, for up to three results per search. Every TMDB request has a time limit and is retried when TMDB is busy (HTTP 429), so a stalled connection can't hang the run.
3.  **Match:** Every candidate is scored. Title similarity is checked against every title the candidate is known by, and the year adds or subtracts points. For a TV show, a filename year later than the show's first-air year is normal (it's usually the season's year) and isn't penalized. Candidates below a minimum score are dropped; if none is left, the file is skipped with the reason.
4.  **Episode lookup:** For episodes, the whole season is fetched once and cached. If the episode isn't in that season, TMDB's episode groups and absolute order are tried, so releases numbered differently from TMDB still land on TMDB's episode. If the best-matching show has no such season at all, other candidates are tried, but only ones that match the release title at least as well and whose year doesn't contradict the filename. The show that places a season is used for all of that season's files.
5.  **IDs:** With the Plex template, the IMDb ID of the matched movie or show is looked up on TMDB. If that lookup fails, so does the file.
6.  **Format:** The naming template is filled from the matched record (titles, year, IDs, episode title) and the filename (technical tags).
7.  **Organize:** Folders are created and the file is hardlinked or moved into place, unless something is already at the target, an earlier file of the run took it (see [Existing files at the target](#existing-files-at-the-target)), or the library is on another volume than the file (see [File Operations](#-file-operations)). In `--test` mode, nothing is created, moved or linked, but these checks run all the same.

## 🩺 Troubleshooting

Run with `--test --verbose` first. The log shows what was parsed from each filename, which candidates were found, and how each one scored.

| Message                                                                     | What to do                                                                                                                  |
| --------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------- |
| `no confident match for '…'` / `No match for '…'`                           | Check the parsed title in the verbose log. Set the title with `-t`, and the year with `-y` if the wrong year won.            |
| `…; its number may be an episode's (use -t for a show, or remove the number for a movie)` | The name starts with a number in square brackets, and Plexify can't tell a movie's place in a collection from an episode. For a show, set its title with `-t`. For a movie, remove the number from the file name. |
| `No season number found in filenames, defaulting to Season 1`               | Set the season with `-s`.                                                                                                   |
| `… names an arc that matches no season title of …; set the season with -s/--season` | TMDB doesn't tag this arc with a season. Set the season with `-s`.                                                   |
| `episode SxEy not found`                                                    | The release is numbered differently from TMDB. Place it with `-s` and `--episode-offset`.                                    |
| `… is numbered differently by episode groups …`                             | Several TMDB episode groups fit, so Plexify won't guess. Place the season with `-s` and `--episode-offset`.                  |
| `No movie has the ID … in the path; matching by title` / `No show has …`    | TMDB has no record with the ID in the file or folder name (it was merged or deleted), so the title was searched. Check the result; if a folder's tag is stale, fix or remove it. |
| `Warning: the ID … in the path is the movie '…', not '…'; matching by title` | The tag names another title, or one from another year than the name, so the tag was ignored and the title was searched. Fix or remove the tag. |
| `Season N is not in …; matched show: …`                                     | The best-matching show didn't have this season, so another show with the same title was used. If that's the wrong one, set the year with `-y`. |
| `target already exists: <path>`                                             | A different file is already there. Use `--overwrite` to replace it, or remove it yourself.                                   |
| `already in the library: <path>`                                            | Nothing to do: the file already is at its target.                                                                           |
| `same target as … earlier in this run: <path>`                              | Two files got the same name, and the first one kept it. To keep the other one instead, organize it on its own with `--overwrite`. |
| `Can't hardlink to another volume (source and destination must be on the same volume/partition)` | Put the library on the same drive as the downloads. `--test` reports this too.                                  |
| `Can't move to another volume: plexify renames files and doesn't copy them …` | With `--mode MOVE`, the source and the library must also be on the same drive.                                              |
| `Hardlink failed: … (source and destination must be on the same volume/partition)` / `Can't move '…' to '…': …` | The system refused the hardlink or move. Across drives, the check above normally catches this first; a network share and a local path to the same disk, or two Docker mounts from one file system, get here (see [File Operations](#-file-operations)). |
| `… is a symlink to … that won't resolve from the library …`                 | A relative symlink can't be moved. Use `HARDLINK` mode, or make the symlink absolute. See [Symlinked sources](#symlinked-sources). |
| `Moving the symlink back to '…' failed (…), so it is at '…': move it back by hand.` | Moving a symlink into the library failed, and so did moving it back. Move it from the path shown back to the source folder yourself; the rest of the message says why the first move failed. |
| `… (broken symlink: its target doesn't exist or can't be reached)`          | The symlink points at a file that isn't there, often on a mount that isn't mounted or a network share that is offline. Mount or reconnect it and run again. See [Symlinked sources](#symlinked-sources). |
| `TMDB request timed out …` / `TMDB request failed …: <reason>`              | TMDB didn't answer in time, or the connection failed. Check your connection (and proxy) and run again; those files count as failed. If it happens on the first check, the run stops with `TMDB is unreachable` before any file. |
| `… TMDB stopped answering …`                                                | Three TMDB requests in a row got no answer, so the rest of the run doesn't wait for it: the files left fail at once (and count as failed), unless their show and season were already looked up. Run again once TMDB is reachable. |
| `HTTP 5xx …` or another network error on a file                             | A TMDB lookup (the search, a season, the IMDb ID) failed, which says nothing about the title. Run again later; those files count as failed. |
| `TMDB sent a response that could not be read …`                             | TMDB's answer came back incomplete, most often right after a request that timed out. Run again; those files count as failed. |
| `TMDB rejected the built-in API key (HTTP 401)`                             | The shared key was revoked. [Use your own key](#3-recommended-use-your-own-tmdb-key).                                       |
| `TMDB rejected your credentials (HTTP 401)`                                 | Check `TMDB_API_ACCESS_TOKEN` / `TMDB_API_KEY` (or the matching flags).                                                     |
| `TMDB rate limit reached (HTTP 429)`                                        | The shared key is busy. [Use your own key](#3-recommended-use-your-own-tmdb-key).                                            |
| `No TMDB credentials, and this build has no built-in key.`                  | Your binary was built without a key. [Set your own](#3-recommended-use-your-own-tmdb-key).                                   |
| An SSL / certificate error on Linux                                         | Plexify uses the system's CA bundle from the usual locations. On an unusual distribution or a minimal container, point `SSL_CERT_FILE` at your CA bundle file. |

### Known limitations

-   **Absolute episode numbers** (`One Piece - 1071`, or `S01E1071`) are placed through the show's TMDB absolute-order episode group. A show without one needs `-s` and `--episode-offset`.
-   **Fansub `Show - NN` names**: a number after ` - ` is read as an episode, so a movie named `Title - 2.mkv` is parsed as one (name it `Title 2 (Year).mkv`). Years are excluded: `Alien - 1979.mkv` stays a movie, and so does any `- 19xx`/`- 20xx`, or a number with a bracketed year after it (`Star Wars - 4 - A New Hope (1977).mkv`). Batch ranges (`Show - 01-12`), specials (`Show - OVA`, `Show - 12.5`) and episode-only names (`01.mkv`) are not recognized.
-   **Multi-episode ranges** must be consecutive episodes of one season. Ranges across seasons (`S01E24-S02E01`) are filed as their first episode, and so is a range TMDB lists as a single episode (*Friends* "The Last One", `10x17-18`).
-   **Release groups**: a scene suffix counts only after a technical tag (`1080p.BluRay.x264-YTS`), so a hyphenated title (`Spider-Man.mkv`) isn't misread. A suffix with no tag before it (`Movie.2019-GROUP.mkv`) and groups signed mid-name or without a hyphen (`Movie.2018.1080p.NTb.mkv`) are not read, except the known groups `LostFilm`, `AniLibria` and `AniLiberty`, which are found anywhere in the name, and also in the release folder's name when the file has no group (AniLiberty signs only its folders). Two releases of the same movie or episode by different groups get different names, so both are kept. Names written before 0.6.0 have no group, so a run over the library itself keeps them. Running Plexify again over the original downloads (kept by the default `HARDLINK` mode) creates the new name next to the old file, which you remove by hand.
-   **Year-numbered seasons** (`S2024E01`) are parsed, but match only if TMDB numbers the show's seasons by year.
-   **Date-based episodes** (`Show.2024.03.15.mkv`) aren't recognized.
-   **One file at a time**: sample files and extras inside a release folder are processed like any other video, and subtitles and other companion files are not carried along.

## 🛠️ Building from Source

Requirements: Git, [Rust](https://www.rust-lang.org/tools/install) (rustup) and a C compiler: `build-essential` on Ubuntu, Visual Studio or its Build Tools with C++ on Windows. rustup installs the Rust version pinned in `rust-toolchain.toml` on the first build. [docs/setup.md](docs/setup.md) has the details for each system.

```bash
git clone https://github.com/Hospes/plexify.git
cd plexify
```

To build a TMDB key into your binary, create `local.properties` in the project root (it is git-ignored). Without a key, the binary needs one at runtime (see [Use your own TMDB key](#3-recommended-use-your-own-tmdb-key)).

```properties
TMDB_API_ACCESS_TOKEN=your_read_access_token
# or
# TMDB_API_KEY=your_api_key
```

At build time, keys are read from environment variables first, then from `local.properties`.

Build and test:

```bash
cargo build --release
cargo test
```

The executable is `target/release/plexify` (`plexify.exe` on Windows). On Linux it needs the glibc of the system it was built on; the released binaries are static instead and run on any Linux. [docs/setup.md](docs/setup.md) shows how to build one.

## 🤝 Contributing

Bug reports, feature requests and pull requests are welcome. For a parsing or matching problem, include the exact filename and the `--test --verbose` output.

-   `main` is protected: changes land through pull requests, and the Linux and Windows CI checks must pass.
-   Commit messages must follow [Conventional Commits](https://www.conventionalcommits.org/) (`feat(parser): …`, `fix(naming): …`), because release notes and version bumps are generated from them.
-   [CLAUDE.md](CLAUDE.md) describes the architecture and the development workflow in more detail.

Releases are cut by pushing a version tag (e.g. `0.3.1`) on `main`. CI then builds the binaries and publishes the GitHub release.

## 📦 Built With

-   [Rust](https://www.rust-lang.org/)
-   [clap](https://github.com/clap-rs/clap) for the command-line interface
-   [curl](https://github.com/alexcrichton/curl-rust) on Windows, and [ureq](https://github.com/algesten/ureq) with [rustls](https://github.com/rustls/rustls) on Linux, for HTTPS requests to the TMDB API
-   [serde](https://serde.rs/) for parsing API responses
-   [regex](https://github.com/rust-lang/regex) and [fancy-regex](https://github.com/fancy-regex/fancy-regex) for reading filenames

## 🎬 Attribution

<a href="https://www.themoviedb.org/"><img src="docs/tmdb-logo.svg" alt="The Movie Database (TMDB)" width="150"></a>

This product uses TMDB and the TMDB APIs but is not endorsed, certified, or otherwise approved by TMDB.

Metadata is provided by [The Movie Database (TMDB)](https://www.themoviedb.org/). The same notice is shown in `plexify --help`.

## 📜 License

This project is licensed under the MIT License. See the [LICENSE](LICENSE) file for details.
