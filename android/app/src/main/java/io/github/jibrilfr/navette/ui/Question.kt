package io.github.jibrilfr.navette.ui

import android.os.SystemClock
import io.github.jibrilfr.navette.platform.Answers
import io.github.jibrilfr.navette.platform.Right
import kotlinx.coroutines.CompletableDeferred

/** Who answered a question of Android. */
internal enum class Answerer {
    PERSON,

    /** Android did not show it: it does not ask anymore. */
    ANDROID,
}

/** What Android asks the person. It is only one at a time: Android would refuse a second one by itself. */
internal class Question(
    private val now: () -> Long = SystemClock::elapsedRealtime,
) {
    private var asked: Asked? = null
    val isOpen: Boolean get() = asked != null

    /** Asks with [show], and waits for the answer. Returns null if a question is already open: nothing is asked. */
    suspend fun ask(
        right: Right,
        show: () -> Unit,
    ): Answerer? {
        if (isOpen) return null
        val current = Asked(right, now())
        asked = current
        show()
        return current.answerer.await()
    }

    /** Android gave an answer. [note] is called first: whoever asked can then rely on it. */
    fun answered(note: (right: Right, isInstant: Boolean) -> Unit) {
        val current = asked ?: return
        asked = null
        val isInstant = now() - current.time < Answers.INSTANT
        note(current.right, isInstant)
        current.answerer.complete(if (isInstant) Answerer.ANDROID else Answerer.PERSON)
    }

    private class Asked(
        val right: Right,
        val time: Long,
    ) {
        val answerer = CompletableDeferred<Answerer>()
    }
}
