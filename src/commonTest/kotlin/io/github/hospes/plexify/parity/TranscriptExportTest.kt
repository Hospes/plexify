package io.github.hospes.plexify.parity

import kotlinx.io.files.Path
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.test.Test
import kotlin.test.assertEquals

/**
 * Exports the golden transcripts of `TranscriptTest` to `testdata/transcripts/transcripts.json`, the reference of the
 * Rust port (rust/MIGRATION.md, Phase 4). `TranscriptTest` holds them as text in its source, and it checks that Kotlin
 * prints exactly that text, so this export reads them from the source: each test's name, and its concise and verbose
 * transcript, trimmed as `trimMargin` trims them. Their scenarios are code, which the Rust test ports scenario for
 * scenario. Test code only. Fails and rewrites the file when it is out of date.
 */
class TranscriptExportTest {

    @Test
    fun `the exported transcripts match TranscriptTest`() {
        val source = readText(Path("src/commonTest/kotlin/io/github/hospes/plexify/core/TranscriptTest.kt")).replace("\r\n", "\n")
        val transcripts = buildJsonArray {
            var name: String? = null
            var current: MutableMap<String, List<String>> = linkedMapOf()
            val lines = source.lines()
            var index = 0
            while (index < lines.size) {
                val line = lines[index]
                TEST_NAME.find(line)?.let { name = it.groupValues[1] }
                val start = BLOCK_START.find(line)
                if (start != null) {
                    val block = mutableListOf<String>()
                    index++
                    while (!BLOCK_END.matches(lines[index])) {
                        block += lines[index]
                        index++
                    }
                    current[start.groupValues[1]] = trimMargin(block)
                    if (current.size == 2) {
                        add(buildJsonObject {
                            put("name", checkNotNull(name) { "a transcript before any test" })
                            put("concise", JsonArray(current.getValue("concise").map(::JsonPrimitive)))
                            put("verbose", JsonArray(current.getValue("verbose").map(::JsonPrimitive)))
                        })
                        current = linkedMapOf()
                    }
                }
                index++
            }
        }
        assertEquals(TranscriptTestCount, transcripts.size, "TranscriptTest's tests, each with two transcripts")
        val export = buildJsonObject { put("transcripts", transcripts) }
        checkExport(Path("testdata/transcripts/transcripts.json"), ExportInputs.json.encodeToString(JsonObject.serializer(), export) + "\n", "transcripts")
    }

    // As TranscriptTest compares them: trimMargin (the margin up to '|' dropped, a blank first and last line dropped),
    // with "${'$'}" as the '$' it stands for.
    private fun trimMargin(block: List<String>): List<String> =
        block.joinToString("\n").trimMargin().replace("\${'$'}", "$").lines()

    private companion object {
        val TEST_NAME = Regex("""^\s*fun `(.+)`\(\)""")
        val BLOCK_START = Regex("""^\s*(concise|verbose) = ""${'"'}\s*$""")
        val BLOCK_END = Regex("""^\s*""${'"'},\s*$""")
        const val TranscriptTestCount = 24
    }
}
