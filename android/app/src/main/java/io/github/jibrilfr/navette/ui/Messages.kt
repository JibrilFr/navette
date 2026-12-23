package io.github.jibrilfr.navette.ui

import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Stable
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/** What is said for a moment at the bottom of the screen. */
@Stable
class Messages(
    private val scope: CoroutineScope,
) {
    val host = SnackbarHostState()
    private var last: Job? = null

    /** Returns at once: the button that caused it can be used again before it leaves. It replaces the one before. */
    fun say(text: String) {
        last?.cancel()
        last = scope.launch { host.showSnackbar(text) }
    }
}
