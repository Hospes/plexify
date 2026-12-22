package io.github.hospes.plexify.parity

import kotlinx.io.files.Path
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlin.random.Random

/** Inputs the matching and naming exports share: titles to draw from, and helpers to vary them. */
internal object ExportInputs {

    /** A double exactly, as the hex of its bits: Rust compares it bit for bit. */
    fun bits(value: Double): String = value.toRawBits().toULong().toString(16)

    fun JsonElement?.textOrNull(): String? = (this as? JsonPrimitive)?.takeUnless { it is JsonNull }?.content

    val json = Json { prettyPrint = true; prettyPrintIndent = " " }

    fun array(elements: List<JsonElement>) = JsonArray(elements)

    /** Titles as releases and providers write them, edge cases first. */
    val displayTitles: List<String> = listOf(
        "Inception", "The Boys", "Spider-Man", "Spiderman", "Spider Man: No Way Home", ".hack//SIGN", ".hack", "Hack",
        "Fate/Zero", "Fate\u00A0/Zero", "Part 1/2", "M*A*S*H", "Re:ZERO", "Avatar: The Way of Water", "?", "//", ".", "...", "…", ". . .",
        "...And Justice for All", "Who? What? <Where>", "A|B", "Tab\there", "Line\u0001Break", "  Spaces  around  ",
        "Kimetsu no Yaiba", "Kimetsu no Yaiba: Yuukaku-hen", "Kimetsu no Yaiba Mugen Ressha-hen",
        "Demon Slayer: Entertainment District Arc", "Noah's Arc", "Shingeki no Kyojin", "進撃の巨人", "鬼滅の刃 遊郭編",
        "Сериал", "Матрица", "ΟΔΥΣΣΕΑΣ", "Ὀδυσσεύς", "İstanbul", "Straße", "ǅungla", "Café", "Cafe\u0301",
        "Emoji \uD83D\uDE00 Show",
        "Devil May Cry", "Devil May Cry 2", "Shuumatsu no Walkure III", "Gate", "Gate S2", "86", "1917", "2001",
        "Blade Runner 2049", "Doctor Who", "Space 1999", "The Office (US)", "Kaiju No. 8", "Ranma ½",
        "Word ".repeat(70).trim(), "Ж".repeat(150), "x".repeat(260), "A Very Long Title That Is Cut " + "Long ".repeat(50),
    )

    /** Titles the parser read from real release names: what a search starts from. */
    fun parsedTitles(): List<String> {
        val cases = Json.parseToJsonElement(readText(Path("testdata/parser/expected.json"))).jsonArray
        return cases.mapNotNull { case ->
            val output = case.jsonObject["output"]!!.jsonObject
            (output["title"] ?: output["showTitle"]).textOrNull()
        }.filter { it.isNotEmpty() }.distinct()
    }

    /**
     * The titles to compare. Kotlin counts UTF-16 units, so an emoji counts twice there and once in Rust: a title with
     * one scores a little differently, and is left out.
     */
    fun titlesToCompare(): List<String> = (displayTitles + parsedTitles()).filter { title -> title.none { it.isSurrogate() } }

    /** [title] as another source might write it: cased, punctuated or misspelled differently. */
    fun vary(title: String, random: Random): String = when (random.nextInt(9)) {
        0 -> title.lowercase()
        1 -> title.uppercase()
        2 -> title.replace(" ", ".")
        3 -> title.filter { it.isLetterOrDigit() || it == ' ' }
        // Drop one character, never half of a surrogate pair: a lone surrogate can't be written to the file
        4 -> random.nextInt(maxOf(title.length, 1)).let { index ->
            if (title.length > 3 && !title[index].isSurrogate()) title.removeRange(index..index) else title
        }
        5 -> title + listOf(" Arc", " -hen", " hen", " 編", " 2", " II", ": The Movie", " (2019)").random(random)
        6 -> title.split(' ').let { words -> if (words.size > 1) words.drop(1).joinToString(" ") else title }
        7 -> title.replaceFirstChar { it.uppercase() }
        else -> title
    }

    fun yearText(random: Random, around: Int): String? = when (random.nextInt(14)) {
        0 -> null
        1 -> ""
        2 -> "abc"
        3 -> "MMX"
        4 -> "+$around"
        5 -> "-$around"
        6 -> "99999999999"
        else -> (around + random.nextInt(-3, 4)).toString()
    }

    fun JsonObject.string(key: String): String? = this[key].textOrNull()
}
