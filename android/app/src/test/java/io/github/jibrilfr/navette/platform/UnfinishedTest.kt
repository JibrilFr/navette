package io.github.jibrilfr.navette.platform

import io.github.jibrilfr.navette.R
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

class UnfinishedTest {
    @get:Rule val folder = TemporaryFolder()

    @Test
    fun `what did not leave is told at the next start, and only once`() {
        val before = Unfinished(directory())
        val left = before.note("a.pdf", listOf("PC"))
        before.note("b.pdf", listOf("PC", ""))
        before.forget(left)
        val next = Unfinished(directory())
        assertEquals(listOf(Unsent("b.pdf", listOf("PC", ""), R.string.file_interrupted)), next.take())
        assertEquals(emptyList<Unsent>(), next.take())
    }

    @Test
    fun `two files with the same name stay two files`() {
        val unfinished = Unfinished(directory())
        val first = unfinished.note("a.pdf", listOf("PC"))
        unfinished.note("a.pdf", listOf("PC"))
        unfinished.forget(first)
        assertEquals(1, unfinished.take().size)
    }

    @Test
    fun `a name on two lines stays one name`() {
        val unfinished = Unfinished(directory())
        unfinished.note("a\nb.pdf", listOf("PC"))
        assertEquals(listOf("a b.pdf"), unfinished.take().map(Unsent::name))
    }

    @Test
    fun `nothing is told the first time`() = assertEquals(emptyList<Unsent>(), Unfinished(directory()).take())

    private fun directory() = File(folder.root, "unfinished")
}
