package io.github.jibrilfr.navette.platform

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class UnseenTest {
    private val unseen = Unseen()
    private var now = 0L

    @Test
    fun `a few files are shown one by one, many are counted`() {
        repeat(MOST) { addToDisplayed("$it") }
        assertFalse(unseen.areMany)
        for (index in MOST until 40) addToDisplayed("$index")
        assertTrue(unseen.areMany)
        assertEquals(40, unseen.count)
        assertEquals((39 downTo 40 - MOST).map(Int::toString), unseen.files.map(Unseen.One::tag))
    }

    @Test
    fun `a file that the person opened does not count anymore`() {
        add("a")
        add("b", displayed = listOf("a"))
        now += 60_000
        add("c", displayed = listOf("a"))
        assertEquals(listOf("c", "a"), unseen.files.map(Unseen.One::tag))
        assertEquals(2, unseen.count)
    }

    @Test
    fun `what Android does not show yet still counts`() {
        add("a")
        now += 100
        add("b")
        assertEquals(2, unseen.count)
    }

    @Test
    fun `once the person dismissed all of them, it starts again`() {
        repeat(40) { addToDisplayed("$it") }
        now += 60_000
        add("new")
        assertEquals(1, unseen.count)
        assertFalse(unseen.areMany)
    }

    @Test
    fun `the same file is only there once`() {
        add("a")
        add("a", displayed = listOf("a"))
        assertEquals(1, unseen.count)
    }

    private fun addToDisplayed(tag: String) = add(tag, unseen.files.map(Unseen.One::tag))

    private fun add(
        tag: String,
        displayed: List<String> = emptyList(),
    ) = unseen.add(Unseen.One(tag, "$tag.jpg", now), displayed.toSet())
}
