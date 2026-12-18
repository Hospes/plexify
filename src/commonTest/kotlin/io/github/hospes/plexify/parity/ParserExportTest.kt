package io.github.hospes.plexify.parity

import io.github.hospes.plexify.core.corpus.animeNames
import io.github.hospes.plexify.core.corpus.idAndMultiEpisodeNames
import io.github.hospes.plexify.core.corpus.sceneNames
import io.github.hospes.plexify.domain.model.MediaId
import io.github.hospes.plexify.domain.model.ParsedMediaInfo
import io.github.hospes.plexify.domain.service.MediaFilenameParser
import kotlinx.io.buffered
import kotlinx.io.files.Path
import kotlinx.io.files.SystemFileSystem
import kotlinx.io.readString
import kotlinx.io.writeString
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import kotlin.test.Test
import kotlin.test.fail

/**
 * Exports what the Kotlin filename parser makes of each input to `testdata/parser/expected.json`, the reference the
 * Rust port is tested against (rust/MIGRATION.md, "Shared test data"). Test code only: the parser itself is frozen.
 *
 * The inputs are the corpus names, every name the parser tests use (`inputs-kotlin-tests.json`) and edge cases where
 * Kotlin/Native's regex and text rules differ from Rust's (`inputs-edge-cases.json`, each with its reason).
 *
 * The test fails when the committed file differs from what the parser gives now, and writes the new file: review it
 * with `git diff` and commit it. Inputs may not hold 2028-2031: whether those count as release years changes with the
 * clock before the migration ends, which would change the file from one year to the next.
 */
class ParserExportTest {

    private val dir = Path("testdata/parser")
    private val json = Json { prettyPrint = true; prettyPrintIndent = " " }

    @Test
    fun `the exported parser results match the parser`() {
        val inputs = corpusInputs() + readInputs("inputs-kotlin-tests.json") + readInputs("inputs-edge-cases.json")
        val unique = inputs.distinct()
        unique.forEach { input ->
            val clockDependent = CLOCK_DEPENDENT_YEAR.find(listOfNotNull(input.name, input.parent, input.grandparent).joinToString("/"))
            if (clockDependent != null) fail("Input $input holds ${clockDependent.value}, which counts as a release year only from a later year on")
        }

        val exported = json.encodeToString(JsonArray.serializer(), buildJsonArray {
            unique.forEach { input ->
                add(buildJsonObject {
                    put("input", input.toJson())
                    put("output", MediaFilenameParser.parse(input.name, input.parent, input.grandparent).toJson())
                })
            }
        }) + "\n"

        val file = Path(dir, "expected.json")
        val committed = if (SystemFileSystem.exists(file)) SystemFileSystem.source(file).buffered().use { it.readString() } else null
        if (committed?.replace("\r\n", "\n") == exported) return
        SystemFileSystem.sink(file).buffered().use { it.writeString(exported) }
        fail("$file was out of date and has been rewritten (${unique.size} cases): review it with git diff and commit it")
    }

    private data class Input(val name: String, val parent: String?, val grandparent: String?)

    // "folder/file" and "show/season/file", as the corpus lists them
    private fun corpusInputs(): List<Input> = (animeNames + sceneNames + idAndMultiEpisodeNames).map { path ->
        val parts = path.split('/')
        Input(parts.last(), parts.getOrNull(parts.size - 2), parts.getOrNull(parts.size - 3))
    }

    private fun readInputs(fileName: String): List<Input> {
        val text = SystemFileSystem.source(Path(dir, fileName)).buffered().use { it.readString() }
        return Json.parseToJsonElement(text).jsonArray.map { element ->
            val fields = element.jsonObject
            fun field(key: String) = (fields[key] as? JsonPrimitive)?.takeUnless { it is JsonNull }?.content
            Input(field("name")!!, field("parent"), field("grandparent"))
        }
    }

    private fun Input.toJson(): JsonObject = buildJsonObject {
        put("name", name)
        put("parent", parent)
        put("grandparent", grandparent)
    }

    private fun ParsedMediaInfo.toJson(): JsonObject = buildJsonObject {
        when (val info = this@toJson) {
            is ParsedMediaInfo.Movie -> {
                put("kind", "movie")
                put("title", info.title)
                put("year", info.year)
            }
            is ParsedMediaInfo.Episode -> {
                put("kind", "episode")
                put("showTitle", info.showTitle)
                put("season", info.season)
                put("episode", info.episode)
                put("lastEpisode", info.lastEpisode)
                put("year", info.year)
                put("bareShowYear", info.bareShowYear)
                put("numberedSeason", info.numberedSeason?.let {
                    buildJsonObject { put("showTitle", it.showTitle); put("season", it.season) }
                } ?: JsonNull)
            }
        }
        put("resolution", resolution)
        put("quality", quality)
        put("hdr", hdr)
        put("releaseGroup", releaseGroup)
        put("edition", edition)
        put("mediaId", mediaId?.toJson() ?: JsonNull)
    }

    private fun MediaId.toJson(): JsonElement = buildJsonObject {
        put("database", database.name)
        put("id", id)
        put("fromTitle", fromTitle)
    }

    private companion object {
        val CLOCK_DEPENDENT_YEAR = Regex("""(?<!\d)20(?:2[89]|3[01])(?!\d)""")
    }
}
