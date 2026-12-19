package io.github.hospes.plexify.parity

import io.github.hospes.plexify.core.DefaultFileOrganizer
import io.github.hospes.plexify.core.OrganizeOutcome
import io.github.hospes.plexify.core.ProcessorRun
import io.github.hospes.plexify.core.RecordingOrganizer
import io.github.hospes.plexify.core.corpus.NO_IMDB_ID
import io.github.hospes.plexify.core.corpus.TmdbFixture
import io.github.hospes.plexify.core.corpus.animeNames
import io.github.hospes.plexify.core.corpus.corpusTmdb
import io.github.hospes.plexify.core.corpus.idAndMultiEpisodeNames
import io.github.hospes.plexify.core.corpus.sceneNames
import io.github.hospes.plexify.core.corpus.tmdbFixture
import io.github.hospes.plexify.core.runProcessor
import io.github.hospes.plexify.data.tmdb.TmdbResponder
import io.github.hospes.plexify.data.tmdb.capped
import io.github.hospes.plexify.data.tmdb.mockProvider
import io.github.hospes.plexify.data.tmdb.tokenCredentials
import io.github.hospes.plexify.domain.service.PathFormatter
import io.github.hospes.plexify.domain.strategy.NamingStrategy
import kotlinx.io.files.Path
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.putJsonObject
import kotlin.test.Test

/**
 * Exports what Kotlin's processor does with the corpus to `testdata/corpus/`, the reference of the Rust port
 * (rust/MIGRATION.md, Phase 4): real release names through the real parser, processor, `TmdbProvider` and organizer (in
 * test mode), against the hand-written TMDB of `CorpusTmdb.kt`, as `CorpusTest` and `RequestBudgetTest` run them.
 *
 * `tmdb.json` holds what each fake TMDB answers: a body by request key, and the keys TMDB answers with a 404 on
 * purpose; any other request gets the 404 too (see `TmdbResponder`). `runs.json` holds each run: its names and template,
 * everything it printed (concise and verbose, with the temporary folders as `<source>` and `<library>`), every request
 * in order (path and parameters), its counts, where each file went (as `CorpusTest` describes it), and the
 * `CorpusTest` block a corpus test compares. Test code only. Fails and rewrites a file when it is out of date.
 */
class CorpusExportTest {

    @Test
    fun `the exported corpus matches Kotlin`() = capped(600_000) {
        val fixtures = linkedMapOf(
            "corpus" to corpusTmdb,
            "gourmet" to gourmet("tt2364582"),
            "gourmet without IMDb ID" to gourmet(NO_IMDB_ID),
        )
        val export = buildJsonObject {
            putJsonObject("fixtures") {
                for ((name, answers) in fixtures) putJsonObject(name) {
                    putJsonObject("bodies") { answers.bodies.entries.sortedBy { it.key }.forEach { (key, body) -> put(key, body) } }
                    putJsonArray("notFound") { answers.notFound.sorted().forEach { add(JsonPrimitive(it)) } }
                }
            }
        }
        checkExport(Path("testdata/corpus/tmdb.json"), ExportInputs.json.encodeToString(JsonObject.serializer(), export) + "\n", "corpus TMDB")

        val runs = buildJsonArray {
            // CorpusTest: each corpus with both templates, and its block.
            val corpora = listOf(
                "anime releases" to animeNames,
                "scene movies and shows" to sceneNames,
                "names with IDs and multi-episode names" to idAndMultiEpisodeNames,
            )
            for ((name, names) in corpora) {
                val templateRuns = TEMPLATES.map { template -> run(name, "corpus", fixtures.getValue("corpus"), names, template) }
                templateRuns.forEach { add(it.json) }
            }
            // CorpusTest's round trip: every name the corpora's runs write, run again.
            for (template in TEMPLATES) {
                val written = corpora.flatMap { (_, names) ->
                    val run = process(fixtures.getValue("corpus"), names, template, verbose = false).first
                    names.mapNotNull { libraryPath(run, it) }
                }
                add(run("names plexify writes", "corpus", fixtures.getValue("corpus"), written, template).json)
            }
            // RequestBudgetTest's scenarios.
            for ((name, names, template) in budgets) add(run(name, "corpus", fixtures.getValue("corpus"), names, template).json)
            // ImdbIdFromAliasLookupTest: the show by its alias and by its title, with and without an IMDb ID.
            for (fixture in listOf("gourmet", "gourmet without IMDb ID")) {
                for (name in listOf("Kodoku.no.Gurume.S01E01.1080p.mkv", "The.Solitary.Gourmet.S01E01.1080p.mkv")) {
                    add(run("a show by an alias or its title", fixture, fixtures.getValue(fixture), listOf(name), NamingStrategy.Plex).json)
                }
            }
        }
        val runsExport = buildJsonObject { put("runs", runs) }
        checkExport(Path("testdata/corpus/runs.json"), ExportInputs.json.encodeToString(JsonObject.serializer(), runsExport) + "\n", "corpus runs")
    }

    private class Run(val json: JsonObject)

    /** One run of [names] with [template], concise and verbose, each with a fresh processor and TMDB. */
    private suspend fun run(name: String, fixtureName: String, fixture: TmdbFixture.Answers, names: List<String>, template: NamingStrategy): Run {
        val (concise, _) = process(fixture, names, template, verbose = false)
        val (verbose, tmdb) = process(fixture, names, template, verbose = true)
        val counts = "${verbose.stats.organized} organized, ${verbose.stats.skipped} skipped, ${verbose.stats.failed} failed"
        return Run(buildJsonObject {
            put("name", name)
            put("fixture", fixtureName)
            put("template", template.name)
            putJsonArray("files") { names.forEach { add(JsonPrimitive(it)) } }
            put("counts", counts)
            putJsonObject("outcomes") { names.forEach { put(it, describe(verbose, it)) } }
            putJsonArray("requests") {
                for (request in tmdb.requests) add(buildJsonObject {
                    put("path", request.url.encodedPath)
                    put("parameters", JsonArray(request.url.parameters.entries().sortedBy { it.key }.flatMap { (key, values) ->
                        values.map { JsonArray(listOf(JsonPrimitive(key), JsonPrimitive(it))) }
                    }))
                })
            }
            put("concise", JsonArray(concise.output.map(::JsonPrimitive)))
            put("verbose", JsonArray(verbose.output.map(::JsonPrimitive)))
        })
    }

    private suspend fun process(fixture: TmdbFixture.Answers, names: List<String>, template: NamingStrategy, verbose: Boolean): Pair<ProcessorRun<*>, TmdbResponder> {
        val tmdb = TmdbResponder(fixture.bodies, fixture.notFound)
        val organizer = RecordingOrganizer(DefaultFileOrganizer(PathFormatter(), template))
        val run = runProcessor(
            mockProvider(credentials = tokenCredentials, handler = tmdb.handler),
            *names.toTypedArray(),
            namingStrategy = template,
            verbose = verbose,
            organizer = organizer,
        )
        check(tmdb.unanswered.isEmpty()) { "The fixture has no answer for: ${tmdb.unanswered.distinct()}" }
        return run to tmdb
    }

    /** Where the file went, relative to the library, if it was organized (as CorpusTest has it). */
    private fun libraryPath(run: ProcessorRun<*>, name: String): String? =
        (run.outcomeOf(name)?.getOrNull() as? OrganizeOutcome.Organized)?.path?.relative()

    /** As CorpusTest describes where a file went. */
    private fun describe(run: ProcessorRun<*>, name: String): String = when (val outcome = run.outcomeOf(name)) {
        null -> "(not organized)"
        else -> outcome.fold(
            onSuccess = { if (it is OrganizeOutcome.Organized) it.path.relative() else "${it::class.simpleName} ${it.path.relative()}" },
            onFailure = { "failed: ${it.message}" },
        )
    }

    private fun Path.relative() = toString().replace('\\', '/').replace(LIBRARY, "")

    // ImdbIdFromAliasLookupTest's TMDB.
    private fun gourmet(imdb: String) = tmdbFixture {
        tv(1, "The Solitary Gourmet", 2012, original = "孤独のグルメ", imdb = imdb) {
            alias("Kodoku no Gurume", type = "Romaji")
            season(1, 1..12)
        }
        search("kodoku no gurume", "tv/1")
        search("the solitary gourmet", "tv/1")
    }

    // RequestBudgetTest's scenarios, by its test names.
    private val budgets = listOf(
        Triple("one season of a show", sceneNames.filter { it.startsWith("Breaking Bad S01/") }, NamingStrategy.Jellyfin),
        Triple("an arc show", animeNames.filter { it.startsWith("Kimetsu") }, NamingStrategy.Jellyfin),
        Triple("a cour placed through episode groups", animeNames.filter { it.startsWith("Gate S2/") }, NamingStrategy.Jellyfin),
        Triple("a movie with a year retry", listOf("Dracula.1974.720p.BluRay.mkv"), NamingStrategy.Jellyfin),
        Triple(
            "a movie with a year retry in two versions",
            listOf("Dracula.1974.720p.BluRay.mkv", "Dracula.1974.1080p.BluRay.x264-AMIABLE.mkv"),
            NamingStrategy.Jellyfin,
        ),
        Triple(
            "a movie in two versions",
            listOf("Inception.2010.1080p.BluRay.x264-YTS.mkv", "Inception.2010.1080p.BluRay.x264-SPARKS.mkv"),
            NamingStrategy.Jellyfin,
        ),
        Triple(
            "a plex run",
            sceneNames.filter { it.startsWith("Breaking Bad S01/") } +
                listOf("Inception.2010.1080p.BluRay.x264-YTS.mkv", "Inception.2010.1080p.BluRay.x264-SPARKS.mkv"),
            NamingStrategy.Plex,
        ),
        Triple("an arc show with plex", animeNames.filter { it.startsWith("Kimetsu") }, NamingStrategy.Plex),
        Triple(
            "a plex library run again",
            listOf(
                "Breaking Bad (2008) {imdb-tt0903747}/Season 01/Breaking Bad (2008) - S01E01 - Episode 1 - [720p] [BluRay].mkv",
                "Breaking Bad (2008) {imdb-tt0903747}/Season 01/Breaking Bad (2008) - S01E02 - Episode 2 - [720p] [BluRay].mkv",
                "Breaking Bad (2008) {imdb-tt0903747}/Season 01/Breaking Bad (2008) - S01E07 - Episode 7 - [720p] [BluRay].mkv",
                "Inception (2010) {imdb-tt1375666}/Inception (2010) - [1080p] [BluRay] [YTS].mkv",
                "Inception (2010) {imdb-tt1375666}/Inception (2010) - [1080p] [BluRay] [SPARKS].mkv",
            ),
            NamingStrategy.Plex,
        ),
    )

    private companion object {
        val TEMPLATES = listOf(NamingStrategy.Jellyfin, NamingStrategy.Plex)

        // The library runProcessor files into, as CorpusTest strips it.
        val LIBRARY = Regex("""^(?:.*/)?plexify-processor-test-\d+/library/""")
    }
}
