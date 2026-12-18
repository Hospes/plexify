package io.github.hospes.plexify.parity

import kotlinx.io.buffered
import kotlinx.io.files.Path
import kotlinx.io.files.SystemFileSystem
import kotlinx.io.readString
import kotlinx.io.writeString
import kotlin.test.fail

/**
 * Checks an exported file against what Kotlin produces now: passes when they are equal (line endings aside), else
 * writes [content] to [file] and fails, so the change shows in `git diff`.
 */
internal fun checkExport(file: Path, content: String, what: String) {
    val committed = if (SystemFileSystem.exists(file)) SystemFileSystem.source(file).buffered().use { it.readString() } else null
    if (committed?.replace("\r\n", "\n") == content) return
    file.parent?.let { SystemFileSystem.createDirectories(it) }
    SystemFileSystem.sink(file).buffered().use { it.writeString(content) }
    fail("$file was out of date and has been rewritten ($what): review it with git diff and commit it")
}

internal fun readText(file: Path): String = SystemFileSystem.source(file).buffered().use { it.readString() }
