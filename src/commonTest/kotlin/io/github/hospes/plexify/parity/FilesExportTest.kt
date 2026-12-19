package io.github.hospes.plexify.parity

import io.github.hospes.plexify.core.FileNameOrder
import io.github.hospes.plexify.core.corpus.animeNames
import io.github.hospes.plexify.core.corpus.sceneNames
import kotlinx.io.files.Path
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.random.Random
import kotlin.test.Test

/**
 * Exports how Kotlin's [FileNameOrder] sorts names, to `testdata/files/name-order.json`, the reference of the Rust port
 * (rust/MIGRATION.md, Phase 5): which file of a folder comes first decides which of two files with the same target keeps
 * it. The names are the corpus's folders and files, the titles the parser read, and edge cases: numbers with leading
 * zeros or past `Long`, case, letters outside ASCII, and characters outside the BMP. Records the whole list sorted, and
 * the sign of the comparison of random pairs. Test code only. Fails and rewrites the file when it is out of date.
 */
class FilesExportTest {

    @Test
    fun `the exported name order matches Kotlin`() {
        val random = Random(20261219)
        val corpus = (animeNames + sceneNames).flatMap { it.split('/') }
        val edges = listOf(
            "E2", "E02", "e2", "E10", "E1", "e10", "E002", "E0", "E00", "E", "", "2", "10", "02", "a2b", "a10b", "a2c",
            "a02b", "A2B", "a b", "a_b", "a.b", "a-b", "Z", "z", "_", "~", "Ä", "ä", "Ä2", "ä10", "Straße", "STRASSE",
            "İstanbul", "istanbul", "ǅ", "ǆ", "Σ", "σ", "ς", "١٢", "12", "\uD835\uDD38", "\uD83D\uDE00 1", "\uD83D\uDE00 01",
            "x".repeat(40) + "1", "x".repeat(40) + "01", "9".repeat(30), "9".repeat(30) + "0", "0".repeat(30) + "9",
            "Show - S01E09.mkv", "Show - S01E10.mkv", "Show - S01E009.mkv", "show - s01e10.mkv", "Show [01].mkv",
            "Show [1].mkv", "Show 1.mkv", "Show 1a.mkv", "Show 1 .mkv",
        )
        val names = (edges + corpus + ExportInputs.displayTitles + ExportInputs.parsedTitles()).distinct()
        val shuffled = names.shuffled(random)
        val export = buildJsonObject {
            put("sorted", JsonArray(shuffled.sortedWith(FileNameOrder).map { JsonPrimitive(it) }))
            put("pairs", buildJsonArray {
                repeat(3000) {
                    val a = names.random(random)
                    val b = if (random.nextInt(4) == 0) ExportInputs.vary(a, random) else names.random(random)
                    add(buildJsonArray {
                        add(JsonPrimitive(a))
                        add(JsonPrimitive(b))
                        add(JsonPrimitive(FileNameOrder.compare(a, b).coerceIn(-1, 1)))
                    })
                }
            })
        }
        checkExport(Path("testdata/files/name-order.json"), ExportInputs.json.encodeToString(kotlinx.serialization.json.JsonObject.serializer(), export) + "\n", "file name order")
    }
}
