package io.github.hospes.plexify.parity

import io.github.hospes.plexify.data.AliasCache
import io.github.hospes.plexify.data.AliasLookup
import io.github.hospes.plexify.data.tmdb.TmdbCredentials
import io.github.hospes.plexify.data.tmdb.TmdbProvider
import io.github.hospes.plexify.data.tmdb.TmdbTimeouts
import io.github.hospes.plexify.domain.model.AlternativeTitles
import io.github.hospes.plexify.domain.model.CanonicalMedia
import io.github.hospes.plexify.domain.model.ExternalIds
import io.github.hospes.plexify.domain.model.MediaId
import io.github.hospes.plexify.domain.model.MediaSearchResult
import io.github.hospes.plexify.domain.service.MetadataService
import io.github.hospes.plexify.domain.strategy.NamingStrategy
import io.github.hospes.plexify.logging.LoggingContext
import io.github.hospes.plexify.parity.ExportInputs.bits
import io.ktor.client.engine.mock.*
import io.ktor.client.network.sockets.*
import io.ktor.client.plugins.*
import io.ktor.client.request.*
import io.ktor.http.*
import kotlinx.coroutines.runBlocking
import kotlinx.io.IOException
import kotlinx.io.files.Path
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.JsonUnquotedLiteral
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.ExperimentalSerializationApi
import kotlin.random.Random
import kotlin.test.Test

/**
 * Exports what Kotlin's [TmdbProvider] and [MetadataService] do against a TMDB that answers at random, to
 * `testdata/tmdb/expected.json`, the reference of the Rust port (rust/MIGRATION.md, Phase 3). Each scenario runs a few
 * calls with one provider; the fake TMDB picks each answer when the request arrives (a body for the endpoint, an HTTP
 * error, a timeout, a connection error or a body that can't be read) and the file records it, so Rust can give the same
 * answers in the same order. Recorded: every request (path, parameters, headers, request timeout), every back-off
 * (rounded down to the second: Ktor adds up to a second at random), and each call's result or error and log lines.
 * An error is recorded by its class and message: Plexify prints only the message, and callers tell failures apart by
 * class. Test code only. Fails and rewrites the file when it is out of date.
 */
class TmdbExportTest {

    private val random = Random(20261221)

    // The title of the call being made, which the fake TMDB sometimes lists among a record's aliases.
    private var callTitle = ""
    private val titles = ExportInputs.displayTitles.filter { it.length < 60 } + ExportInputs.parsedTitles().take(150)

    @Test
    fun `the exported TMDB behavior matches Kotlin`() {
        val scenarios = buildJsonArray { repeat(500) { add(runBlocking { scenario() }) }
            // TMDB redirecting a request to itself forever: Ktor gives up after 20 sends
            repeat(3) { add(runBlocking { scenario(forcedMode = "redirectLoop") }) } }
        val export = buildJsonObject { put("scenarios", scenarios) }
        checkExport(Path("testdata/tmdb/expected.json"), ExportInputs.json.encodeToString(JsonObject.serializer(), export) + "\n", "TMDB")
    }

    // --- One scenario: credentials, a naming strategy, a few calls against one fake TMDB ---

    private class Exchange(val request: JsonObject, val response: JsonObject)

    private suspend fun scenario(forcedMode: String? = null): JsonObject {
        val credentials = when (random.nextInt(5)) {
            0 -> TmdbCredentials("user-key", null, TmdbCredentials.Source.USER)
            1 -> TmdbCredentials(null, "user-token", TmdbCredentials.Source.USER)
            2 -> TmdbCredentials("built-in-key", null, TmdbCredentials.Source.BUILT_IN)
            3 -> TmdbCredentials(null, "built-in-token", TmdbCredentials.Source.BUILT_IN)
            else -> TmdbCredentials("user-key", "user-token", TmdbCredentials.Source.USER)
        }
        val unreachableAfter = listOf(3, 3, 2).random(random)
        val strategy = if (random.nextBoolean()) NamingStrategy.Plex else NamingStrategy.Jellyfin
        // Mostly answers, an outage (no answers), a rate limit (429s), or the quirks of HTTP (redirects, odd content
        // types and lengths, bodies kotlinx reads by its own rules)
        val mode = forcedMode ?: listOf("answers", "answers", "answers", "outage", "rateLimit", "quirks", "quirks").random(random)
        val failureRate = when (mode) {
            "answers" -> listOf(0, 1, 3, 6).random(random)
            "quirks" -> listOf(5, 8, 12).random(random)
            "redirectLoop" -> 20
            else -> listOf(10, 14, 18).random(random)
        }
        val exchanges = mutableListOf<Exchange>()
        val waits = mutableListOf<Long>()
        val timeouts = TmdbTimeouts(unreachableAfter = unreachableAfter, retryDelay = { waits += it })
        val provider = TmdbProvider(credentials, timeouts) { MockEngine { request -> answer(request, mode, failureRate, exchanges) } }
        val service = MetadataService(listOf(provider), strategy)

        val calls = buildJsonArray {
            var lastResults: List<MediaSearchResult> = emptyList()
            repeat(random.nextInt(1, 6)) {
                val lines = mutableListOf<String>()
                val verbose = random.nextInt(4) != 0
                val logging = LoggingContext(verbose = verbose, output = { lines += it })
                val firstWait = waits.size
                val firstExchange = exchanges.size
                val (call, result) = with(logging) { call(provider, service, lastResults) { lastResults = it } }
                add(buildJsonObject {
                    put("call", call)
                    put("verbose", verbose)
                    put("result", result)
                    put("log", JsonArray(lines.map { JsonPrimitive(it) }))
                    put("exchanges", JsonArray(exchanges.drop(firstExchange).map { buildJsonObject { put("request", it.request); put("response", it.response) } }))
                    put("waits", JsonArray(waits.drop(firstWait).map { JsonPrimitive(it / 1000 * 1000) }))
                })
            }
        }
        return buildJsonObject {
            put("credentials", buildJsonObject {
                put("apiKey", credentials.apiKey)
                put("accessToken", credentials.accessToken)
                put("source", credentials.source.name)
            })
            put("mode", mode)
            put("unreachableAfter", unreachableAfter)
            put("strategy", strategy.name)
            put("calls", calls)
        }
    }

    // A call of the provider or the service, and its result as JSON.
    context(logging: LoggingContext)
    private suspend fun call(
        provider: TmdbProvider,
        service: MetadataService,
        lastResults: List<MediaSearchResult>,
        remember: (List<MediaSearchResult>) -> Unit,
    ): Pair<JsonObject, JsonElement> {
        val title = titles.random(random)
        callTitle = title
        val year = listOf(null, "2010", "1999", "2022").random(random)
        val show = CanonicalMedia.TvShow(title, listOf(null, 2010).random(random), tmdbId = listOf("1396", "8864", null).random(random))
        val movie = CanonicalMedia.Movie(title, 2010, tmdbId = listOf("603", "27205", null).random(random))
        val id = when (random.nextInt(3)) {
            0 -> MediaId(MediaId.Database.TMDB, listOf("603", "1396", "0").random(random))
            1 -> MediaId(MediaId.Database.IMDB, listOf("tt0133093", "tt0903747").random(random))
            else -> MediaId(MediaId.Database.TMDB, "8864", fromTitle = true)
        }
        val season = listOf(0, 1, 2, 5).random(random)
        val results = lastResults.ifEmpty { List(random.nextInt(1, 5)) { searchResult(title) } }
        val cache = if (random.nextBoolean()) "none" else "memory"
        val withExternalIds = random.nextBoolean()
        val searched = { found: Result<List<MediaSearchResult>> -> found.onSuccess(remember).let(::results) }
        return when (random.nextInt(18)) {
            0 -> obj("verifyCredentials") to unit(provider.verifyCredentials())
            1 -> obj("search", "title" to title, "year" to year) to searched(provider.search(title, year))
            2 -> obj("searchMovies", "title" to title, "year" to (year ?: "2010")) to searched(provider.searchMovies(title, year ?: "2010"))
            3 -> callJson("withAlternativeTitles", results, title, cache, withExternalIds) to
                withAliases(cache) { provider.withAlternativeTitles(results, title, it, withExternalIds) }
            4 -> obj("movie", "id" to id) to result(provider.movie(id)) { it.toJson() }
            5 -> obj("show", "id" to id) to result(provider.show(id)) { it.toJson() }
            6 -> obj("season", "show" to show, "season" to season) to result(provider.season(show, season)) { it.toJson() }
            7 -> obj("episodeGroups", "show" to show) to result(provider.episodeGroups(show)) { groups -> JsonArray(groups.map { it.toJson() }) }
            8 -> (if (random.nextBoolean()) movie else show).let { media ->
                obj("externalIds", "media" to media) to result(provider.externalIds(media)) { it.toJson() }
            }
            9 -> obj("service.search", "title" to title, "year" to year) to searched(service.search(title, year))
            10 -> obj("service.searchMovies", "title" to title, "year" to (year ?: "2010")) to searched(service.searchMovies(title, year ?: "2010"))
            11 -> callJson("service.withAlternativeTitles", results, title, cache, null) to
                withAliases(cache) { service.withAlternativeTitles(results, title, it) }
            12 -> obj("service.findMovie", "id" to id) to result(service.findMovie(id)) { it?.toJson() ?: JsonNull }
            13 -> obj("service.findShow", "id" to id) to result(service.findShow(id)) { it?.toJson() ?: JsonNull }
            14 -> obj("service.getSeason", "show" to show, "season" to season) to result(service.getSeason(show, season)) { it.toJson() }
            15 -> obj("service.getEpisodeGroups", "show" to show) to result(service.getEpisodeGroups(show)) { groups -> JsonArray(groups.map { it.toJson() }) }
            16 -> obj("service.getExternalIds", "media" to movie) to result(service.getExternalIds(movie)) { it?.toJson() ?: JsonNull }
            else -> obj("service.getExternalIds", "media" to show) to result(service.getExternalIds(show)) { it?.toJson() ?: JsonNull }
        }
    }

    private fun searchResult(title: String): MediaSearchResult = if (random.nextBoolean()) {
        MediaSearchResult.Movie(title, "2010", tmdbId = listOf("603", "27205").random(random), provider = "TMDb", matchConfidence = listOf(10.0, 59.9, 60.0, 100.0).random(random))
    } else {
        MediaSearchResult.TvShow(title, "2010", tmdbId = listOf("1396", "8864").random(random), provider = listOf("TMDb", "tmdb", "imdb").random(random), matchConfidence = listOf(10.0, 59.9, 60.0).random(random))
    }

    // --- The fake TMDB ---

    private fun MockRequestHandleScope.answer(request: HttpRequestData, mode: String, failureRate: Int, exchanges: MutableList<Exchange>): HttpResponseData {
        val path = request.url.encodedPath
        val requestJson = buildJsonObject {
            put("scheme", request.url.protocol.name)
            put("host", request.url.host)
            put("port", request.url.port)
            put("path", path)
            put("parameters", buildJsonArray {
                request.url.parameters.entries().sortedBy { it.key }.forEach { (name, values) ->
                    values.forEach { add(buildJsonArray { add(JsonPrimitive(name)); add(JsonPrimitive(it)) }) }
                }
            })
            put("authorization", request.headers[HttpHeaders.Authorization])
            put("requestTimeoutMillis", request.getCapabilityOrNull(HttpTimeoutCapability)?.requestTimeoutMillis)
        }
        val roll = random.nextInt(20)
        val outcome = when {
            // A record or season TMDB doesn't have is routine for the optional lookups and the seasons.
            roll >= failureRate && (path.endsWith("/alternative_titles") || "/season/" in path || request.url.parameters["append_to_response"] != null) &&
                random.nextInt(6) == 0 -> "notFound"
            roll >= failureRate -> "ok"
            mode == "outage" -> listOf("timeout", "timeout", "connectionError", "connectionErrorPlain", "serverError").random(random)
            mode == "rateLimit" -> listOf("rateLimited", "rateLimited", "rateLimited", "timeout").random(random)
            mode == "redirectLoop" -> "loop"
            mode == "quirks" -> listOf("redirect", "redirect", "brokenJson", "brokenJson", "brokenJson", "oddContentType", "oddContentType", "lengthMismatch", "rateLimited").random(random)
            else -> listOf("notFound", "unauthorized", "rateLimited", "serverError", "timeout", "connectionError", "connectionErrorPlain",
                "notJson", "brokenJson", "brokenJson", "oddContentType", "redirect", "redirect", "lengthMismatch").random(random)
        }
        val failure = when (outcome) {
            "timeout" -> ConnectTimeoutException("connect timed out")
            "connectionError" -> IOException("Connection failed for request: GET https://api.themoviedb.org$path. Reason: Could not resolve host")
            "connectionErrorPlain" -> IOException("Network is unreachable")
            else -> null
        }
        if (failure != null) {
            exchanges += Exchange(requestJson, buildJsonObject { put("outcome", outcome); put("failure", failure.message) })
            throw failure
        }
        val json = "Content-Type" to ContentType.Application.Json.toString()
        val reply: Triple<Int, List<Pair<String, String>>, String> = when (outcome) {
            "ok" -> Triple(200, listOf(json), body(path))
            "notFound" -> Triple(404, listOf(json), TMDB_NOT_FOUND)
            "unauthorized" -> Triple(401, emptyList(), "")
            "rateLimited" -> Triple(429, listOfNotNull(RETRY_AFTER.random(random)?.let { "Retry-After" to it }), "")
            "serverError" -> Triple(500, emptyList(), "")
            "notJson" -> Triple(200, listOf("Content-Type" to "text/html"), "<html>busy</html>")
            "brokenJson" -> Triple(200, listOf(json), broken(body(path)))
            "oddContentType" -> Triple(200, listOf("Content-Type" to CONTENT_TYPES.random(random)), body(path))
            "loop" -> Triple(302, listOf("Location" to path), "")
            "redirect" -> Triple(
                listOf(301, 302, 303, 307, 308, 300, 304).random(random),
                listOfNotNull(redirectLocation(path)?.let { "Location" to it }),
                "",
            )
            else -> body(path).let { body ->
                val size = body.encodeToByteArray().size
                Triple(200, listOf(json, "Content-Length" to listOf("${size + random.nextInt(1, 9)}", "$size", "${size - 3}", "-1", "x").random(random)), body)
            }
        }
        val (status, headers, body) = reply
        exchanges += Exchange(requestJson, buildJsonObject {
            put("outcome", outcome)
            put("status", status)
            put("headers", JsonArray(headers.map { (name, value) -> buildJsonArray { add(JsonPrimitive(name)); add(JsonPrimitive(value)) } }))
            put("body", body)
        })
        return respond(body, HttpStatusCode.fromValue(status), headersOf(*headers.map { (name, value) -> name to listOf(value) }.toTypedArray()))
    }

    // Where a redirect points: the same host or another, absolute or relative, or nowhere.
    private fun redirectLocation(path: String): String? = listOf(
        null, "$path?page=2", "https://api.themoviedb.org$path", "https://api.themoviedb.org:443$path?moved=1", "https://API.TheMovieDB.org$path",
        "https://other.example.org$path", "https://api.themoviedb.org:8443$path", "http://api.themoviedb.org$path", "moved", "//api.themoviedb.org$path",
        "/3/a%20b?q=a+b&q=c%26d",
    ).random(random)

    // [body] with one of its objects missing a key, or one of its numbers written another way (an exponent, quoted, a
    // plus sign), which kotlinx reads or rejects by its own rules.
    @OptIn(ExperimentalSerializationApi::class)
    private fun broken(body: String): String {
        fun JsonElement.mutate(): JsonElement = when (this) {
            is JsonObject -> if (isNotEmpty() && random.nextInt(3) == 0) {
                JsonObject(this - keys.random(random))
            } else if (isNotEmpty()) {
                val key = keys.random(random)
                JsonObject(this + (key to getValue(key).mutate()))
            } else this
            is JsonArray -> if (isNotEmpty()) random.nextInt(size).let { index -> JsonArray(mapIndexed { i, item -> if (i == index) item.mutate() else item }) } else this
            is JsonPrimitive -> if (!isString && content.toLongOrNull() != null) {
                when (random.nextInt(4)) {
                    0 -> JsonUnquotedLiteral("${content}e0")
                    1 -> JsonPrimitive(content)
                    2 -> JsonPrimitive("+$content")
                    else -> JsonUnquotedLiteral("${content}0e-1")
                }
            } else this
            else -> this
        }
        return ExportInputs.json.parseToJsonElement(body).mutate().toString()
    }

    // A body for the endpoint [path] names, TMDB-like, with the variations TMDB sends: missing and empty dates, null
    // lists, numbers and strings for IDs, extra keys.
    private fun body(path: String): String {
        val p = path.removePrefix("/3/")
        return when {
            p == "authentication" -> """{"success":true,"status_code":1,"status_message":"Success."}"""
            p == "search/multi" -> """{"page":1,"results":[${List(random.nextInt(0, 6)) { item(withType = true) }.joinToString(",")}],"total_results":9}"""
            p == "search/movie" -> """{"page":1,"results":[${List(random.nextInt(0, 5)) { movieItem(withType = false) }.joinToString(",")}]}"""
            p.startsWith("find/") -> """{"movie_results":[${List(random.nextInt(0, 2)) { movieItem(false) }.joinToString(",")}],"tv_results":[${List(random.nextInt(0, 2)) { tvItem(false) }.joinToString(",")}],"person_results":[]}"""
            p.endsWith("/alternative_titles") -> if (p.startsWith("movie/")) """{"id":1,"titles":${altTitles()}}""" else """{"id":1,"results":${altTitles()}}"""
            p.endsWith("/external_ids") -> """{"id":1,"imdb_id":${listOf("\"tt0133093\"", "\"\"", "null").random(random)},"tvdb_id":5}"""
            Regex("""tv/\d+/season/\d+""").matches(p) -> season(p.substringAfterLast('/').toInt())
            p.endsWith("/episode_groups") -> """{"id":1,"results":[${List(random.nextInt(0, 9)) { index ->
                """{"id":"g$index","name":"Group $index","type":${listOf(0, 1, 2, 2, 2, 3, 4, 5, 6, 7, 8).random(random)},"group_count":2,"episode_count":24}""" }.joinToString(",")}]}"""
            p.startsWith("tv/episode_group/") -> episodeGroup(p.substringAfterLast('/'))
            p.startsWith("movie/") -> """{"id":${id()},"title":${str(titles.random(random))},"original_title":${optStr()},"release_date":${date()},"imdb_id":${listOf("\"tt0133093\"", "\"\"", "null").random(random)}${if (random.nextBoolean()) ""","alternative_titles":{"titles":${altTitles()}}""" else ""}}"""
            p.startsWith("tv/") -> {
                val name = titles.random(random)
                val original = if (random.nextInt(4) == 0) null else titles.random(random)
                """{"id":${id()},"name":${str(name)},"original_name":${original?.let(::str) ?: "null"},"first_air_date":${date()}${if (random.nextBoolean()) ""","external_ids":{"imdb_id":${listOf("\"tt0903747\"", "\"\"", "null").random(random)}}""" else ""}${if (random.nextBoolean()) ""","alternative_titles":{"results":${altTitles(listOfNotNull(name, original, callTitle))}}""" else ""}}"""
            }
            else -> "{}"
        }
    }

    private fun str(text: String) = JsonPrimitive(text).toString()
    private fun optStr() = if (random.nextInt(4) == 0) "null" else str(titles.random(random))
    private fun id() = if (random.nextInt(4) == 0) "\"${random.nextInt(1, 99999)}\"" else random.nextInt(1, 99999).toString()
    // U+001C is whitespace to Kotlin and U+0085 is not, unlike to Rust.
    private fun date() = listOf("\"2010-07-16\"", "\"1999-03-31\"", "\"\"", "null", "\"2022\"", "\"-01-01\"", "\"\\u001C-01-01\"", "\"\\u0085-01-01\"").random(random)
    private fun item(withType: Boolean) = when (random.nextInt(6)) {
        0 -> """{"media_type":"person","id":${id()},"name":${str(titles.random(random))}}"""
        1, 2 -> tvItem(withType)
        else -> movieItem(withType)
    }
    private fun movieItem(withType: Boolean) = item(if (withType) "movie" else null, listOfNotNull(
        "\"id\":${id()}", "\"title\":${str(titles.random(random))}", "\"original_title\":${str(titles.random(random))}",
        if (random.nextBoolean()) "\"release_date\":${date()}" else null, "\"popularity\":1.5"))
    private fun tvItem(withType: Boolean) = item(if (withType) "tv" else null, listOfNotNull(
        "\"id\":${id()}", "\"name\":${str(titles.random(random))}", "\"original_name\":${str(titles.random(random))}",
        if (random.nextBoolean()) "\"first_air_date\":${date()}" else null))
    // TMDB writes media_type among the other keys, not always first, which sends kotlinx down another decoding path.
    private fun item(mediaType: String?, fields: List<String>): String {
        val all = fields.toMutableList()
        if (mediaType != null) all.add(random.nextInt(all.size + 1), "\"media_type\":\"$mediaType\"")
        return all.joinToString(",", "{", "}")
    }
    // Sometimes lists one of the record's [own] titles, tagged with a season or not.
    private fun altTitles(own: List<String> = listOf(callTitle)): String = if (random.nextInt(6) == 0) "null" else "[${List(random.nextInt(0, 5)) {
        val type = listOf(null, "", "Season 2", "Season 5 Romaji", "S3", "season 02", "Specials", "Shortened title").random(random)
        val title = if (random.nextInt(4) == 0) own.random(random) else titles.random(random)
        """{"iso_3166_1":"JP","title":${str(title)},"type":${type?.let(::str) ?: "null"}}"""
    }.joinToString(",")}]"
    private fun season(number: Int) = """{"_id":"x","id":${random.nextInt(1, 999)},"name":"Season $number","season_number":$number,"episodes":[${List(random.nextInt(0, 6)) { index ->
        """{"id":${random.nextInt(1, 9999)},"name":${str(titles.random(random))},"episode_number":${index + 1},"season_number":$number}""" }.joinToString(",")}]}"""
    private fun episodeGroup(id: String) = """{"id":"$id","name":"Group $id","type":${random.nextInt(1, 8)},"groups":[${List(random.nextInt(0, 3)) { part ->
        """{"id":"p$part","name":"Part $part","order":${random.nextInt(0, 3)},"episodes":[${List(random.nextInt(0, 4)) { index ->
            """{"name":"Episode $index","order":${random.nextInt(0, 5)},"season_number":${random.nextInt(0, 3)},"episode_number":${index + 1}}""" }.joinToString(",")}]}""" }.joinToString(",")}]}"""

    // --- JSON of inputs and results ---

    private fun obj(call: String, vararg arguments: Pair<String, Any?>): JsonObject = buildJsonObject {
        put("name", call)
        for ((key, value) in arguments) put(key, value.toJsonValue())
    }

    private fun callJson(call: String, results: List<MediaSearchResult>, title: String, cache: String, withExternalIds: Boolean?) =
        obj(call, "results" to results, "title" to title, "cache" to cache, "withExternalIds" to withExternalIds)

    private fun Any?.toJsonValue(): JsonElement = when (this) {
        null -> JsonNull
        is String -> JsonPrimitive(this)
        is Int -> JsonPrimitive(this)
        is Boolean -> JsonPrimitive(this)
        is MediaId -> buildJsonObject { put("database", database.name); put("id", id); put("fromTitle", fromTitle) }
        is MediaSearchResult -> toJson()
        is CanonicalMedia.TvShow -> buildJsonObject { put("kind", "tv"); put("title", title); put("year", year); put("imdbId", imdbId); put("tmdbId", tmdbId) }
        is CanonicalMedia.Movie -> buildJsonObject { put("kind", "movie"); put("title", title); put("year", year); put("imdbId", imdbId); put("tmdbId", tmdbId) }
        is List<*> -> JsonArray(map { it.toJsonValue() })
        else -> error("no JSON for $this")
    }

    private fun MediaSearchResult.toJson(): JsonObject = buildJsonObject {
        put("kind", if (this@toJson is MediaSearchResult.Movie) "movie" else "tv")
        put("title", title); put("year", year); put("imdbId", imdbId); put("tmdbId", tmdbId); put("provider", provider)
        put("matchConfidence", bits(matchConfidence))
        put("originalTitle", originalTitle)
        put("alternativeTitles", JsonArray(alternativeTitles.map { JsonPrimitive(it) }))
        if (this@toJson is MediaSearchResult.TvShow) {
            put("seasonTitles", JsonArray(seasonTitles.map { (t, s) -> buildJsonArray { add(JsonPrimitive(t)); add(JsonPrimitive(s)) } }))
        }
    }

    private fun CanonicalMedia.Episode.toJson() = buildJsonArray { add(JsonPrimitive(season)); add(JsonPrimitive(episode)); add(JsonPrimitive(title)) }

    private fun CanonicalMedia.Season.toJson() = buildJsonObject {
        put("show", show.toJsonValue())
        put("seasonNumber", seasonNumber)
        put("episodes", JsonArray(episodes.map { it.toJson() }))
    }

    private fun CanonicalMedia.EpisodeGroup.toJson() = buildJsonObject {
        put("name", name); put("type", type.name)
        put("parts", JsonArray(parts.map { part -> buildJsonObject { put("name", part.name); put("order", part.order); put("episodes", JsonArray(part.episodes.map { it.toJson() })) } }))
    }

    private fun ExternalIds.toJson() = buildJsonObject { put("imdbId", imdbId) }

    private fun AlternativeTitles.toJson() = buildJsonObject {
        put("titles", JsonArray(titles.map { JsonPrimitive(it) }))
        put("seasonTitles", JsonArray(seasonTitles.map { (t, s) -> buildJsonArray { add(JsonPrimitive(t)); add(JsonPrimitive(s)) } }))
    }

    private fun <T> result(outcome: Result<T>, json: (T) -> JsonElement): JsonElement = outcome.fold(
        onSuccess = { buildJsonObject { put("ok", json(it)) } },
        onFailure = { error ->
            buildJsonObject {
                put("error", buildJsonObject {
                    put("kind", error::class.simpleName)
                    put("message", error.message)
                })
            }
        },
    )

    private fun unit(outcome: Result<Unit>) = result(outcome) { JsonNull }
    private fun results(outcome: Result<List<MediaSearchResult>>) = result(outcome) { found -> JsonArray(found.map { it.toJson() }) }

    // Runs an alias lookup with no cache or with one that keeps each record's lookup, and returns the result with the
    // fetches the cache saw.
    private suspend fun withAliases(cache: String, lookup: suspend (AliasCache) -> Result<List<MediaSearchResult>>): JsonElement {
        if (cache == "none") return results(lookup(AliasCache.NONE))
        val kept = LinkedHashMap<String, AliasLookup>()
        val fetches = mutableListOf<JsonElement>()
        val memory = AliasCache { result, fetch ->
            val key = "${result::class.simpleName}:${result.tmdbId}"
            kept[key]?.aliases ?: fetch().also { found ->
                kept[key] = found
                fetches += buildJsonObject { put("key", key); put("aliases", found.aliases.toJson()); put("externalIds", found.externalIds?.toJson() ?: JsonNull) }
            }.aliases
        }
        val outcome = lookup(memory)
        return buildJsonObject {
            put("outcome", results(outcome))
            put("fetches", JsonArray(fetches))
        }
    }

    private companion object {
        val RETRY_AFTER = listOf(null, null, "3", "0", " 2", "-1", "abc", "99999999999999999", "\u0663", "10")
        val CONTENT_TYPES = listOf(
            "application/vnd.tmdb+json; charset=utf-8", "text/x+json", "application/vnd.x+JSON", "APPLICATION/JSON", "application/json, text/html",
            "text/html, application/json", "application/json;", "foo", "/json", "application/ json", "appli cation/json", "  ", "*",
            "application/json; charset=\"utf,8\", text/html", "application/json/x", "application/jsonp",
        )
        const val TMDB_NOT_FOUND = """{"success":false,"status_code":34,"status_message":"The resource you requested could not be found."}"""
    }
}
