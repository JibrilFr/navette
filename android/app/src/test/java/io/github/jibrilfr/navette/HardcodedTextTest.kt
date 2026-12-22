package io.github.jibrilfr.navette

import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/**
 * Displayed texts live in `res/values/strings.xml`, translated in `res/values-fr/` (CONTRIBUTING.md). Android Lint
 * only spots texts written directly in XML layouts; this test does the same for the Kotlin code, where the app
 * displays a text (`Text("…")`, `contentDescription = "…"`, notifications…). A text made only of numbers, symbols or
 * values (`"$done / $total"`, `" · "`) is allowed.
 */
class HardcodedTextTest {
    private val displayCall =
        Regex(
            """(?:\bText\(|\b(?:text|title|label|contentDescription|onClickLabel|stateDescription|placeholder)""" +
                """\s*=\s*|\bsetContent(?:Title|Text)\()\s*"((?:[^"\\\n]|\\.)*)"""",
        )
    private val template = Regex("""\$\{[^}]*}|\$[A-Za-z_][A-Za-z0-9_]*""")
    private val words = Regex("[A-Za-zÀ-ÿ]{2,}")

    /** Proper names shown as they are in every language. */
    private val allowed = setOf("Navette")

    @Test
    fun `no displayed text is written in the Kotlin code`() {
        val sources = File("src/main/java")
        assertTrue("Run from the app module: src/main/java not found", sources.isDirectory)
        val found =
            sources
                .walk()
                .filter { it.extension == "kt" }
                .flatMap { file ->
                    file.readLines().withIndex().flatMap { (i, line) ->
                        displayCall
                            .findAll(line)
                            .map { it.groupValues[1] }
                            .filter { it !in allowed && words.containsMatchIn(template.replace(it, "")) }
                            .map { "${file.path}:${i + 1}: \"$it\"" }
                    }
                }.toList()
        assertTrue("Texts to move into res/values/strings.xml:\n" + found.joinToString("\n"), found.isEmpty())
    }
}
