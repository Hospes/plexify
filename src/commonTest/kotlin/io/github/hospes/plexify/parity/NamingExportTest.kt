package io.github.hospes.plexify.parity

import io.github.hospes.plexify.domain.model.CanonicalMedia
import io.github.hospes.plexify.domain.model.ParsedMediaInfo
import io.github.hospes.plexify.domain.service.PathFormatter
import io.github.hospes.plexify.domain.service.isNamedById
import io.github.hospes.plexify.domain.strategy.NamingStrategy
import kotlinx.io.files.Path
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.random.Random
import kotlin.test.Test

/**
 * Exports what Kotlin's naming strategies and [PathFormatter] give for generated inputs to
 * `testdata/naming/expected.json`, the reference of the Rust port (rust/MIGRATION.md, Phase 2): the built-in templates
 * and custom templates that reach the formatter's other branches, titles real and odd, long names. A path is exported as
 * its segments. Test code only. Fails and rewrites the file when it is out of date.
 */
class NamingExportTest {

    private val random = Random(20261219)
    private val titles = ExportInputs.displayTitles + ExportInputs.parsedTitles()
    private val formatter = PathFormatter()

    private val movieTemplates: List<Pair<String, String>> = listOf(
        NamingStrategy.Plex.movieFolderTemplate to NamingStrategy.Plex.movieFileTemplate,
        NamingStrategy.Jellyfin.movieFolderTemplate to NamingStrategy.Jellyfin.movieFileTemplate,
        "{CleanTitle}" to "{year}.{ext}",
        "Movies" to "{year}.{ext}",
        "Movies" to "{year}.{EXT}",
        "{CleanTitle}" to "x".repeat(300) + ".{ext}",
        "{CleanTitle}" to "x".repeat(251) + ".{ext}",
        "{CleanTitle}" to "{CleanTitle} - {CleanTitle}.{ext}",
        "{CleanTitle} {imdb-{imdbid}} {tmdb-{tmdbid}}" to "{CleanTitle}{version}.{ext}",
        "{CleanTitle} [tmdbid-{tmdbid}]" to "{CleanTitle} [imdbid-{imdbid}] {tmdb-{tmdbid}}.{ext}",
        "{CleanTitle}{year}" to "{cleantitle} ({YEAR}){VERSION}.{EXT}",
        "({year})" to "{season:2}{unknown}.{ext}",
        "{CleanTitle} ({year:6})" to "{CleanTitle} - ({year}) [{year}] - {version}{version}.{ext}",
        "{CleanTitle}" to "{CleanTitle}",
        ". {CleanTitle} ." to "..{CleanTitle}  {year}  ..{ext}",
        "{CleanTitle}" to "{CleanTitle}.{Ext}",
    )

    private val episodeTemplates: List<Triple<String, String, String>> = listOf(
        Triple(NamingStrategy.Plex.tvShowFolderTemplate, NamingStrategy.Plex.seasonFolderTemplate, NamingStrategy.Plex.episodeFileTemplate),
        Triple(NamingStrategy.Jellyfin.tvShowFolderTemplate, NamingStrategy.Jellyfin.seasonFolderTemplate, NamingStrategy.Jellyfin.episodeFileTemplate),
        Triple("{CleanTitle}", "Season {season:3}", "{episode:3} {episodeTitle}{multiEpisode}.{ext}"),
        Triple("{CleanTitle} ({year})", "", "{CleanTitle} S{season}E{episode:4} {episodeTitle} - {episodeTitle}{version}.{ext}"),
        Triple("Shows", "{year}", "{episodeTitle}.{ext}"),
    )

    @Test
    fun `the exported naming results match Kotlin`() {
        val export = buildJsonObject {
            put("strategies", buildJsonArray {
                for (strategy in listOf(NamingStrategy.Plex, NamingStrategy.Jellyfin)) {
                    add(buildJsonObject {
                        put("name", strategy.name)
                        put("movieFolderTemplate", strategy.movieFolderTemplate)
                        put("movieFileTemplate", strategy.movieFileTemplate)
                        put("tvShowFolderTemplate", strategy.tvShowFolderTemplate)
                        put("seasonFolderTemplate", strategy.seasonFolderTemplate)
                        put("episodeFileTemplate", strategy.episodeFileTemplate)
                        put("requiredMetadataFields", buildJsonArray { strategy.requiredMetadataFields().forEach { add(JsonPrimitive(it)) } })
                        put("needsImdbId", strategy.needsImdbId)
                        put("toString", strategy.toString())
                    })
                }
            })
            put("isNamedById", buildJsonArray {
                for (title in titles + listOf("", " ", ". .", "?*", "<>", "\u0001", "a", "\u0085", ".\u0085.", "\u001C", "\u3000")) {
                    add(buildJsonObject { put("title", title); put("namedById", isNamedById(title)) })
                }
            })
            put("paths", buildJsonArray {
                explicitCases().forEach { add(it) }
                repeat(900) { add(pathCase()) }
            })
        }
        checkExport(Path("testdata/naming/expected.json"), ExportInputs.json.encodeToString(JsonObject.serializer(), export) + "\n", "naming")
    }

    // Every template, with and without a year, so no template depends on the random draws.
    private fun explicitCases(): List<JsonObject> = buildList {
        // Long titles of words, ending at every place around the cut: the cut falls before a space, on one, or in a word
        for (extra in 0..12) {
            val title = "Abcd ".repeat(60) + "x".repeat(extra)
            val media = CanonicalMedia.Movie(title, 2010, null, "1")
            val parsed = ParsedMediaInfo.Movie("x", null)
            val (folder, file) = movieTemplates[1]
            add(buildJsonObject {
                put("input", buildJsonObject {
                    put("kind", "movie"); put("title", title); put("year", 2010); put("imdbId", null as String?); put("tmdbId", "1")
                    put("resolution", null as String?); put("quality", null as String?); put("hdr", null as String?)
                    put("edition", null as String?); put("releaseGroup", null as String?); put("sourceFile", "a.mkv")
                    put("templates", buildJsonArray { add(JsonPrimitive(folder)); add(JsonPrimitive(file)) })
                })
                put("output", render { formatter.formatMoviePath(folder, file, media, parsed, Path("a.mkv")) })
            })
        }
        val parsedMovie = ParsedMediaInfo.Movie("x", null, "1080p", "BluRay", null, "YTS", null)
        val parsedEpisode = ParsedMediaInfo.Episode("x", 1, 1, null, "720p", null, null, null, null)
        for (year in listOf(null, 2010)) {
            for ((folder, file) in movieTemplates) {
                val media = CanonicalMedia.Movie("Inception", year, "tt1375666", "27205")
                add(buildJsonObject {
                    put("input", buildJsonObject {
                        put("kind", "movie"); put("title", media.title); put("year", year); put("imdbId", media.imdbId); put("tmdbId", media.tmdbId)
                        put("resolution", parsedMovie.resolution); put("quality", parsedMovie.quality); put("hdr", parsedMovie.hdr)
                        put("edition", parsedMovie.edition); put("releaseGroup", parsedMovie.releaseGroup); put("sourceFile", "Inception.2010.mkv")
                        put("templates", buildJsonArray { add(JsonPrimitive(folder)); add(JsonPrimitive(file)) })
                    })
                    put("output", render { formatter.formatMoviePath(folder, file, media, parsedMovie, Path("Inception.2010.mkv")) })
                })
            }
            for ((show, season, file) in episodeTemplates) {
                val media = CanonicalMedia.Episode(CanonicalMedia.TvShow("The Boys", year, "tt1190634", "76479"), 3, 1, "Payback", 2)
                add(buildJsonObject {
                    put("input", buildJsonObject {
                        put("kind", "episode"); put("title", media.show.title); put("year", year); put("imdbId", media.show.imdbId); put("tmdbId", media.show.tmdbId)
                        put("resolution", parsedEpisode.resolution); put("quality", parsedEpisode.quality); put("hdr", parsedEpisode.hdr)
                        put("edition", parsedEpisode.edition); put("releaseGroup", parsedEpisode.releaseGroup); put("sourceFile", "The.Boys.S03E01.mkv")
                        put("templates", buildJsonArray { add(JsonPrimitive(show)); add(JsonPrimitive(season)); add(JsonPrimitive(file)) })
                        put("season", 3); put("episode", 1); put("episodeTitle", "Payback"); put("lastEpisode", 2)
                    })
                    put("output", render { formatter.formatEpisodePath(show, season, file, media, parsedEpisode, Path("The.Boys.S03E01.mkv")) })
                })
            }
        }
    }

    private fun pathCase(): JsonObject {
        val episode = random.nextBoolean()
        val title = titles.random(random)
        val year = listOf(null, 2010, 1999, 2026, 7).random(random)
        val imdbId = listOf(null, "tt1375666", "tt0133093").random(random)
        val tmdbId = listOf(null, "27205", "1721501").random(random)
        val parsed = parsed(episode)
        val sourceFile = listOf("Some.Release.1080p.mkv", "noext", "movie.MKV", ".mkv", "a.b.c.mp4", "x.", "Фильм.mkv", "x.${"e".repeat(20)}").random(random)
        val input = buildJsonObject {
            put("kind", if (episode) "episode" else "movie")
            put("title", title)
            put("year", year)
            put("imdbId", imdbId)
            put("tmdbId", tmdbId)
            put("resolution", parsed.resolution)
            put("quality", parsed.quality)
            put("hdr", parsed.hdr)
            put("edition", parsed.edition)
            put("releaseGroup", parsed.releaseGroup)
            put("sourceFile", sourceFile)
        }
        return if (!episode) {
            val (folder, file) = movieTemplates.random(random)
            val media = CanonicalMedia.Movie(title, year, imdbId, tmdbId)
            buildJsonObject {
                put("input", JsonObject(input + mapOf("templates" to buildJsonArray { add(JsonPrimitive(folder)); add(JsonPrimitive(file)) })))
                put("output", render { formatter.formatMoviePath(folder, file, media, parsed, Path(sourceFile)) })
            }
        } else {
            val (show, season, file) = episodeTemplates.random(random)
            val seasonNumber = listOf(0, 1, 3, 12, 123, 2024).random(random)
            val episodeNumber = listOf(0, 1, 9, 13, 1071).random(random)
            val lastEpisode = if (random.nextInt(3) == 0) episodeNumber + random.nextInt(1, 4) else null
            val episodeTitle = if (random.nextInt(4) == 0) "" else titles.random(random)
            val media = CanonicalMedia.Episode(CanonicalMedia.TvShow(title, year, imdbId, tmdbId), seasonNumber, episodeNumber, episodeTitle, lastEpisode)
            buildJsonObject {
                put("input", JsonObject(input + mapOf(
                    "templates" to buildJsonArray { add(JsonPrimitive(show)); add(JsonPrimitive(season)); add(JsonPrimitive(file)) },
                    "season" to JsonPrimitive(seasonNumber),
                    "episode" to JsonPrimitive(episodeNumber),
                    "episodeTitle" to JsonPrimitive(episodeTitle),
                    "lastEpisode" to JsonPrimitive(lastEpisode),
                )))
                put("output", render { formatter.formatEpisodePath(show, season, file, media, parsed, Path(sourceFile)) })
            }
        }
    }

    private fun parsed(episode: Boolean): ParsedMediaInfo {
        val resolution = listOf(null, "1080p", "720p", "2160p", "4K").random(random)
        val quality = listOf(null, "BluRay", "WEB-DL", "HDTV").random(random)
        val hdr = listOf(null, null, "HDR10", "DV").random(random)
        val edition = listOf(null, null, "Directors Cut", "Extended").random(random)
        val releaseGroup = listOf(null, "YTS", "SPARKS", "[YTS.MX]", "1080p", "bluray", "AniLibria.TV", "--", "Group/Name", "Ж", "x".repeat(200)).random(random)
        return if (episode) ParsedMediaInfo.Episode("x", 1, 1, null, resolution, quality, hdr, releaseGroup, edition)
        else ParsedMediaInfo.Movie("x", null, resolution, quality, hdr, releaseGroup, edition)
    }

    private fun render(block: () -> Path): JsonObject = try {
        val path = block()
        val segments = generateSequence(path) { it.parent }.map { it.name }.toList().reversed()
        buildJsonObject { put("segments", buildJsonArray { segments.forEach { add(JsonPrimitive(it)) } }) }
    } catch (error: IllegalArgumentException) {
        buildJsonObject { put("error", error.message) }
    }
}
