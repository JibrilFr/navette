package io.github.jibrilfr.navette.platform

import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class StoppedTest {
    private val asked = mutableListOf<String>()
    private var isAccepted = true
    private val stopped =
        Stopped {
            asked += it
            isAccepted
        }

    @Test
    fun `what is stopped leaves the screen`() {
        stop("a")
        assertEquals(setOf("a"), stopped.ids.value)
    }

    @Test
    fun `what goes on is shown again`() {
        isAccepted = false
        stop("a")
        assertEquals(emptySet<String>(), stopped.ids.value)
    }

    @Test
    fun `a file that was copied is stopped under its other name`() {
        assertFalse(stopped.rename("copy-1", "a"))
        stop("copy-1")
        assertEquals(listOf("a"), asked)
        assertEquals(setOf("copy-1", "a"), stopped.ids.value)
        isAccepted = false
        stop("copy-1")
        assertEquals(emptySet<String>(), stopped.ids.value)
    }

    @Test
    fun `a copy that just ended is still to be stopped once the core knows it`() {
        isAccepted = false
        stop("copy-1")
        assertTrue(stopped.rename("copy-1", "a"))
    }

    private fun stop(transfer: String) = runBlocking { stopped.stop(transfer) }
}
