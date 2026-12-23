package io.github.jibrilfr.navette.platform

import io.github.jibrilfr.navette.core.Transfer
import io.github.jibrilfr.navette.core.TransferStage
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class TransferNotificationsTest {
    private val told = Told()
    private val movement = Movement()
    private val checked = listOf(followed(1, 100))
    private val nothing = emptyList<Followed>()

    @Test
    fun `it is told again before Android takes it away`() {
        assertEquals(checked, told.toTell(checked, 0))
        assertEquals(nothing, told.toTell(checked, 29_999))
        assertEquals(checked, told.toTell(checked, 30_000))
        assertEquals(nothing, told.toTell(checked, 31_000))
    }

    @Test
    fun `only what changed is told`() {
        told.toTell(listOf(followed(1, 10), followed(2, 10)), 0)
        assertEquals(listOf(followed(2, 11)), told.toTell(listOf(followed(1, 10), followed(2, 11)), 1_000))
    }

    @Test
    fun `what ended is taken away once`() {
        told.toTell(checked, 0)
        assertEquals(emptySet<Int>(), told.gone(checked))
        assertEquals(setOf(1), told.gone(nothing))
        assertEquals(emptySet<Int>(), told.gone(nothing))
    }

    @Test
    fun `the phone does not stay awake for what is stuck`() {
        assertTrue(movement.isAlive(checked, 1_000_000))
        assertTrue(movement.isAlive(checked, 1_000_000 + LONGEST - 1))
        assertFalse(movement.isAlive(checked, 1_000_000 + LONGEST))
        assertTrue(movement.isAlive(listOf(followed(1, 101)), 1_000_001 + LONGEST))
    }

    private fun followed(
        key: Int,
        done: Int,
    ) = Followed(key, 0, Transfer("a", true, "PC", "film.mp4", TransferStage.CHECKING, done.toULong(), 200uL, 0uL))
}
