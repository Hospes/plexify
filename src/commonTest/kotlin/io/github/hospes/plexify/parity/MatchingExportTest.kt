package io.github.hospes.plexify.parity

import io.github.hospes.plexify.domain.matching.MatchRanker
import io.github.hospes.plexify.domain.matching.awaitingAliases
import io.github.hospes.plexify.domain.matching.calculateTitleConfidence
import io.github.hospes.plexify.domain.matching.consolidate
import io.github.hospes.plexify.domain.matching.format
import io.github.hospes.plexify.domain.matching.levenshtein
import io.github.hospes.plexify.domain.matching.normalizedTitle
import io.github.hospes.plexify.domain.matching.titleSimilarity
import io.github.hospes.plexify.domain.matching.yearScore
import io.github.hospes.plexify.domain.model.CanonicalMedia
import io.github.hospes.plexify.domain.model.MediaSearchResult
import io.github.hospes.plexify.parity.ExportInputs.bits
import kotlinx.io.files.Path
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.random.Random
import kotlin.test.Test

/**
 * Exports what Kotlin's title similarity, year score, score formatting, `toIntOrNull` and [MatchRanker] give for
 * generated inputs to `testdata/matching/expected.json`, the reference of the Rust port (rust/MIGRATION.md, Phase 2).
 * The inputs come from a fixed seed, real titles (the parser export's) and edge cases; the file holds them with the
 * results, doubles as the hex of their bits. Test code only. Fails and rewrites the file when it is out of date.
 */
class MatchingExportTest {

    private val random = Random(20261218)
    private val titles = ExportInputs.displayTitles + ExportInputs.parsedTitles()

    @Test
    fun `the exported matching results match Kotlin`() {
        val export = buildJsonObject {
            put("similarity", similarity())
            put("yearScore", yearScores())
            put("format", formats())
            put("toIntOrNull", toIntOrNull())
            put("ranking", buildJsonArray {
                repeat(700) { add(rankingCase()) }
                repeat(60) { add(weakRankingCase()) }
            })
        }
        checkExport(Path("testdata/matching/expected.json"), ExportInputs.json.encodeToString(JsonObject.serializer(), export) + "\n", "matching")
    }

    private fun similarity() = buildJsonArray {
        val pairs = titles.take(80).zipWithNext() +
            List(1500) { titles.random(random).let { title -> title to if (random.nextBoolean()) ExportInputs.vary(title, random) else titles.random(random) } } +
            listOf("" to "", "" to "a", "İ" to "i", "Spider-Man" to "Spiderman", "\uD835\uDD38" to "a", "ab" to "ba")
        for ((a, b) in pairs) {
            add(buildJsonObject {
                put("a", a)
                put("b", b)
                put("normalizedA", a.normalizedTitle())
                put("levenshtein", levenshtein(a, b))
                put("similarity", bits(titleSimilarity(a.normalizedTitle(), b.normalizedTitle())))
                put("rawSimilarity", bits(titleSimilarity(a, b)))
                put("confidence", bits(calculateTitleConfidence(a, b)))
            })
        }
    }

    private fun yearScores() = buildJsonArray {
        val pairs = listOf(1999, 2010, 2025).flatMap { parsed -> (-6..45).map { diff -> parsed to parsed - diff } } +
            // Int wraps around in the difference
            listOf(Int.MAX_VALUE to Int.MIN_VALUE, Int.MIN_VALUE to Int.MAX_VALUE, Int.MIN_VALUE to 1, Int.MAX_VALUE to -1, Int.MIN_VALUE to 0, 0 to Int.MIN_VALUE)
        for ((parsed, candidate) in pairs) for (isShow in listOf(false, true)) {
            add(buildJsonObject {
                put("parsed", parsed)
                put("candidate", candidate)
                put("isShow", isShow)
                put("score", bits(yearScore(parsed, candidate, isShow)))
            })
        }
    }

    private fun formats() = buildJsonArray {
        val values = listOf(0.0, 25.0, 17.5, 0.005, 0.015, 0.125, 1.005, 2.675, 9.995, 19.999, -0.5, -1.25, -0.004, 1e9, 3e7, 21474836.47,
            Double.NaN, Double.POSITIVE_INFINITY, Double.NEGATIVE_INFINITY, 5.0) + List(200) { random.nextDouble(0.0, 40.0) }
        for (value in values) for (digits in listOf(0, 1, 2, 3)) {
            add(buildJsonObject {
                put("value", bits(value))
                put("digits", digits)
                put("text", value.format(digits))
            })
        }
    }

    private fun toIntOrNull() = buildJsonArray {
        val texts = listOf("", "0", "2010", "+2010", "-2010", "+", "-", "00042", "2147483647", "2147483648", "-2147483648", "-2147483649",
            "99999999999", "\u0662\u0660\u0661\u0660", "\uFF12\uFF10\uFF11\uFF10", "2\u0660", "1e3", " 1", "1 ", "\uD835\uDFCE", "Ⅳ", "²", "12a")
        for (text in texts) add(buildJsonObject { put("text", text); put("value", text.toIntOrNull()) })
    }

    // --- Ranking ---

    private fun rankingCase(): JsonObject {
        // A title ending in an arc ("Yuukaku hen"): the results are mostly about its show, which may not place the arc
        val arcBase = if (random.nextInt(6) == 0) titles.random(random) else null
        val parsedTitle = when {
            arcBase != null -> arcBase + listOf(" hen", " Arc", " arc", "編", " 篇", " HEN ", " hen\u001C", " arc\u0085", " hen\u2028").random(random)
            random.nextInt(6) == 0 -> ""
            else -> titles.random(random)
        }
        val around = listOf(1999, 2010, 2019, 2022, 2025).random(random)
        val parsedYear = ExportInputs.yearText(random, around).takeIf { random.nextInt(3) > 0 }
        val yearOverride = if (random.nextInt(6) == 0) ExportInputs.yearText(random, around) else null
        val results = List(random.nextInt(0, 7)) { result(arcBase ?: parsedTitle, around) }.distinct()
        return rankingCaseOf(parsedTitle, parsedYear, yearOverride, results)
    }

    private fun rankingCaseOf(parsedTitle: String, parsedYear: String?, yearOverride: String?, results: List<MediaSearchResult>): JsonObject {
        val ranker = MatchRanker(yearOverride)
        val ranking = ranker.rank(results, parsedTitle, parsedYear)
        val awaiting = results.awaitingAliases()
        val accepts = mapOf<String, (CanonicalMedia) -> Boolean>(
            "all" to { true },
            "shows" to { it is CanonicalMedia.TvShow },
            "movies" to { it is CanonicalMedia.Movie },
            "withTmdbId" to { media -> ((media as? CanonicalMedia.Movie)?.tmdbId ?: (media as? CanonicalMedia.TvShow)?.tmdbId) != null },
        )
        return buildJsonObject {
            put("input", buildJsonObject {
                put("parsedTitle", parsedTitle)
                put("parsedYear", parsedYear)
                put("yearOverride", yearOverride)
                put("results", buildJsonArray { results.forEach { add(it.toJson()) } })
            })
            put("output", buildJsonObject {
                put("matches", buildJsonArray {
                    ranking.matches.forEach { match ->
                        add(buildJsonObject {
                            put("media", match.media.toJson())
                            put("titleSimilarity", bits(match.titleSimilarity))
                            put("yearScore", match.yearScore?.let { bits(it) })
                            put("titleSeason", match.titleSeason?.let { buildJsonObject { put("season", it.season); put("title", it.title) } } ?: JsonNull)
                            put("namesUnplacedArc", match.namesUnplacedArc)
                            put("score", bits(match.score))
                            put("results", buildJsonArray { match.results.forEach { add(JsonPrimitive(results.indexOf(it))) } })
                        })
                    }
                })
                put("miss", ranking.miss)
                put("trace", buildJsonArray { ranking.trace.forEach { add(JsonPrimitive(it)) } })
                put("awaiting", buildJsonArray { awaiting.forEach { add(JsonPrimitive(results.indexOf(it))) } })
                put("aliasesCanChangeWinner", buildJsonObject {
                    accepts.forEach { (name, accept) -> put(name, ranker.aliasesCanChangeWinner(results, awaiting, parsedTitle, parsedYear, accept)) }
                })
                put("consolidated", if (results.isEmpty()) JsonNull else consolidate(results, parsedYear).toJson())
            })
        }
    }

    // Results that resemble the title only a little, without years and with low confidence: some score under the
    // confidence minimum.
    private fun weakRankingCase(): JsonObject {
        val title = titles.filter { it.length >= 8 }.random(random)
        val results = List(random.nextInt(1, 4)) {
            val kept = title.take((title.length * random.nextDouble(0.38, 0.6)).toInt()).filterNot { it.isSurrogate() }
            MediaSearchResult.Movie(kept + "zq", null, null, listOf(null, "7", "8").random(random), "tmdb", random.nextDouble(0.0, 20.0))
        }.distinct()
        return rankingCaseOf(title, null, null, results)
    }

    private fun result(parsedTitle: String, around: Int): MediaSearchResult {
        val title = when (random.nextInt(4)) {
            0 -> titles.random(random)
            else -> ExportInputs.vary(parsedTitle.ifEmpty { titles.random(random) }, random)
        }
        val year = ExportInputs.yearText(random, around).takeIf { random.nextInt(5) > 0 }
        val tmdbId = listOf(null, "1", "2", "3", "27205").random(random)
        val imdbId = listOf(null, null, "tt1", "tt2").random(random)
        val provider = listOf("tmdb", "tmdb", "tmdb", "imdb").random(random)
        val confidence = when (random.nextInt(24)) {
            0, 1, 2, 3, 4, 5 -> 100.0
            6, 7, 8, 9, 10, 11 -> 0.0
            12 -> Double.NaN
            13 -> Double.POSITIVE_INFINITY
            14 -> -0.0
            else -> random.nextDouble(0.0, 100.0)
        }
        val originalTitle = if (random.nextInt(3) == 0) ExportInputs.vary(title, random) else null
        val aliases = List(random.nextInt(0, 3)) { if (random.nextBoolean()) ExportInputs.vary(parsedTitle, random) else titles.random(random) }
        return if (random.nextBoolean()) {
            MediaSearchResult.Movie(title, year, imdbId, tmdbId, provider, confidence, originalTitle, aliases)
        } else {
            val seasonTitles = LinkedHashMap<String, Int>()
            repeat(random.nextInt(0, 3)) {
                val seasonTitle = if (random.nextBoolean()) ExportInputs.vary(parsedTitle, random) else (aliases + title).random(random)
                seasonTitles[seasonTitle] = random.nextInt(0, 5)
            }
            MediaSearchResult.TvShow(title, year, imdbId, tmdbId, provider, confidence, originalTitle, aliases, seasonTitles)
        }
    }

    private fun MediaSearchResult.toJson(): JsonObject = buildJsonObject {
        put("kind", if (this@toJson is MediaSearchResult.Movie) "movie" else "tv")
        put("title", title)
        put("year", year)
        put("imdbId", imdbId)
        put("tmdbId", tmdbId)
        put("provider", provider)
        put("matchConfidence", bits(matchConfidence))
        put("originalTitle", originalTitle)
        put("alternativeTitles", buildJsonArray { alternativeTitles.forEach { add(JsonPrimitive(it)) } })
        if (this@toJson is MediaSearchResult.TvShow) {
            put("seasonTitles", buildJsonArray {
                seasonTitles.forEach { (title, season) -> add(buildJsonArray { add(JsonPrimitive(title)); add(JsonPrimitive(season)) }) }
            })
        }
    }

    private fun CanonicalMedia.toJson(): JsonElement = when (this) {
        is CanonicalMedia.Movie -> buildJsonObject {
            put("kind", "movie"); put("title", title); put("year", year); put("imdbId", imdbId); put("tmdbId", tmdbId)
        }
        is CanonicalMedia.TvShow -> buildJsonObject {
            put("kind", "tv"); put("title", title); put("year", year); put("imdbId", imdbId); put("tmdbId", tmdbId)
        }
        else -> error("not a movie or show: $this")
    }
}
