package io.github.jibrilfr.navette.ui

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancel
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class MessagesTest {
    private val scope = CoroutineScope(Job() + Dispatchers.Unconfined)
    private val messages = Messages(scope)

    @After
    fun end() = scope.cancel()

    @Test
    fun `a message does not hold back the button that caused it`() {
        val action = Action(scope)
        action.run { messages.say("The clipboard is empty") }
        assertEquals("The clipboard is empty", shown())
        assertFalse(action.isRunning)
    }

    @Test
    fun `the last message replaces the one before`() {
        messages.say("first")
        messages.say("second")
        assertEquals("second", shown())
    }

    private fun shown() =
        messages.host.currentSnackbarData
            ?.visuals
            ?.message
}
