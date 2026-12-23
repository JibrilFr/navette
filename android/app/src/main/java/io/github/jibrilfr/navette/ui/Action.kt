package io.github.jibrilfr.navette.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import io.github.jibrilfr.navette.core.Failure
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** Something that takes a moment: it runs once at a time, and says why it failed. */
class Action(
    private val scope: CoroutineScope,
) {
    var isRunning by mutableStateOf(false)
        private set
    var failure by mutableStateOf<Failure?>(null)

    fun run(action: suspend () -> Unit) {
        if (isRunning) return
        isRunning = true
        failure = null
        scope.launch {
            try {
                action()
            } catch (problem: Failure) {
                failure = problem
            } finally {
                isRunning = false
            }
        }
    }
}

@Composable
fun rememberAction(): Action {
    val scope = rememberCoroutineScope()
    return remember(scope) { Action(scope) }
}
