package io.github.hospes.plexify.parity

import kotlinx.io.files.Path
import kotlin.test.Test

/**
 * Exports the Unicode data Kotlin/Native's text functions and regex use (Unicode 13.0 in Kotlin 2.4.20, newer in
 * Rust) to `testdata/unicode/kotlin-unicode.txt`. The Rust port builds its character checks, case mappings and regex
 * classes from this file, so they follow Kotlin's tables, not Rust's (rust/MIGRATION.md, "Known traps"). Test code
 * only. Fails and rewrites the file when it is out of date, like [ParserExportTest].
 *
 * Every line is `<kind> <hex> ...`:
 * - `category <first> <last> <code>`: `Char.category.code` of each BMP char in the range.
 * - `lowercaseChar <char> <result>` and `uppercaseChar <char> <result>`: the BMP chars these change.
 * - `uppercase <char> <code point>...`: `Char.uppercase()` of the BMP chars it changes.
 * - `lowercase <code point> <code point>...`: `String.lowercase()` of a string of one code point, where it changes.
 * - `cased <first> <last>` and `ignorable <first> <last>`: the code points `String.lowercase()` treats as cased (and
 *   not case-ignorable) or as case-ignorable when it decides on a final sigma, probed through `lowercase()` itself.
 */
class UnicodeExportTest {

    @Test
    fun `the exported Unicode data matches Kotlin's`() {
        val out = StringBuilder()
        out.append("# Kotlin/Native's Unicode data, written by UnicodeExportTest. Do not edit.\n")

        ranges(0..0xFFFF) { it.toChar().category.code }.forEach { (first, last, code) ->
            out.append("category ${hex(first)} ${hex(last)} $code\n")
        }
        for (code in 0..0xFFFF) {
            val char = code.toChar()
            if (char.lowercaseChar() != char) out.append("lowercaseChar ${hex(code)} ${hex(char.lowercaseChar().code)}\n")
        }
        for (code in 0..0xFFFF) {
            val char = code.toChar()
            if (char.uppercaseChar() != char) out.append("uppercaseChar ${hex(code)} ${hex(char.uppercaseChar().code)}\n")
        }
        for (code in 0..0xFFFF) {
            val char = code.toChar()
            val upper = char.uppercase()
            if (upper != char.toString()) out.append("uppercase ${hex(code)} ${codePoints(upper).joinToString(" ") { hex(it) }}\n")
        }
        for (codePoint in codePoints()) {
            val text = string(codePoint)
            val lower = text.lowercase()
            if (lower != text) out.append("lowercase ${hex(codePoint)} ${codePoints(lower).joinToString(" ") { hex(it) }}\n")
        }

        // A final sigma: "XΣ" ends in ς when X is cased and not case-ignorable; "AXΣ" ends in ς when X is either.
        fun endsInFinalSigma(text: String) = text.lowercase().last() == '\u03C2'
        val kinds = codePoints().associateWith { codePoint ->
            val x = string(codePoint)
            when {
                endsInFinalSigma(x + "\u03A3") -> "cased"
                endsInFinalSigma("A" + x + "\u03A3") -> "ignorable"
                else -> null
            }
        }
        for (kind in listOf("cased", "ignorable")) {
            ranges(codePoints()) { if (kinds[it] == kind) kind else null }.filter { it.third != null }.forEach { (first, last, _) ->
                out.append("$kind ${hex(first)} ${hex(last)}\n")
            }
        }

        checkExport(Path("testdata/unicode/kotlin-unicode.txt"), out.toString(), "Unicode data")
    }

    // Every code point but the surrogates, which a Rust string can't hold alone.
    private fun codePoints(): List<Int> = (0..0x10FFFF).filter { it !in 0xD800..0xDFFF }

    private fun string(codePoint: Int): String =
        if (codePoint < 0x10000) codePoint.toChar().toString()
        else (codePoint - 0x10000).let { charArrayOf((0xD800 + (it shr 10)).toChar(), (0xDC00 + (it and 0x3FF)).toChar()).concatToString() }

    private fun codePoints(text: String): List<Int> {
        val result = mutableListOf<Int>()
        var i = 0
        while (i < text.length) {
            val high = text[i]
            if (high.isHighSurrogate() && i + 1 < text.length && text[i + 1].isLowSurrogate()) {
                result += 0x10000 + ((high.code - 0xD800) shl 10) + (text[i + 1].code - 0xDC00)
                i += 2
            } else {
                result += high.code
                i++
            }
        }
        return result
    }

    private fun hex(code: Int): String = code.toString(16).uppercase().padStart(4, '0')

    // Runs of consecutive values with the same key: (first, last, key)
    private fun <K> ranges(values: Iterable<Int>, key: (Int) -> K): List<Triple<Int, Int, K>> {
        val result = mutableListOf<Triple<Int, Int, K>>()
        var start = -1
        var previous = -2
        var current: K? = null
        for (value in values) {
            val k = key(value)
            if (start >= 0 && value == previous + 1 && k == current) {
                previous = value
                continue
            }
            if (start >= 0) @Suppress("UNCHECKED_CAST") result += Triple(start, previous, current as K)
            start = value
            previous = value
            current = k
        }
        if (start >= 0) @Suppress("UNCHECKED_CAST") result += Triple(start, previous, current as K)
        return result
    }
}
