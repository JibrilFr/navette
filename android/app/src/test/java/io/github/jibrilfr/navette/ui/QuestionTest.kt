package io.github.jibrilfr.navette.ui

import io.github.jibrilfr.navette.platform.Right
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Test

class QuestionTest {
    private var now = 1_000L
    private val question = Question { now }
    private var shown = 0
    private val noted = mutableListOf<Boolean>()

    @Test
    fun `a second tap does not ask again, and does not answer`() =
        runBlocking {
            val first = ask()
            assertNull(ask().await())
            assertEquals(1, shown)
            answer(after = 2_000)
            assertEquals(Answerer.PERSON, first.await())
            assertEquals(listOf(false), noted)
        }

    @Test
    fun `an answer that comes at once is not from the person`() =
        runBlocking {
            val asked = ask()
            answer(after = 200)
            assertEquals(Answerer.ANDROID, asked.await())
            assertEquals(listOf(true), noted)
        }

    @Test
    fun `it can ask again after an answer`() =
        runBlocking {
            val first = ask()
            answer(after = 2_000)
            first.await()
            assertFalse(question.isOpen)
            val second = ask()
            answer(after = 2_000)
            assertEquals(Answerer.PERSON, second.await())
            assertEquals(2, shown)
        }

    /** Runs until it waits for the answer. */
    private fun CoroutineScope.ask() =
        async(start = CoroutineStart.UNDISPATCHED) { question.ask(Right.CAMERA) { shown++ } }

    private fun answer(after: Long) {
        now += after
        question.answered { _, isInstant -> noted += isInstant }
    }
}
