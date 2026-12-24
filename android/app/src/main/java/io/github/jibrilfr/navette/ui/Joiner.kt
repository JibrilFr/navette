package io.github.jibrilfr.navette.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.retain.retain
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.withResumed
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.platform.LocalNetwork
import io.github.jibrilfr.navette.platform.Right
import kotlinx.coroutines.launch

/** A code to join with, and the address of the relay if the person typed one. */
internal class ReadCode(
    val text: String,
    val relay: String,
)

/** Joins with a code, once Android asked what it must. */
@Stable
internal class Joiner(
    private val action: Action,
    private val code: MutableState<ReadCode?>,
) {
    val isRunning get() = action.isRunning
    val failure get() = action.failure

    fun join(
        text: String,
        relay: String = "",
    ) {
        if (code.value == null) code.value = ReadCode(text, relay)
    }
}

/** The code survives a turn of the screen while Android asks its question, but is never written anywhere. */
@Composable
internal fun rememberJoiner(
    session: Session,
    rights: Rights,
): Joiner {
    val context = LocalContext.current
    val lifecycle = LocalLifecycleOwner.current
    val action = rememberAction()
    val code = retain { mutableStateOf<ReadCode?>(null) }
    var wasAsked by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(code.value) {
        val read = code.value ?: return@LaunchedEffect
        action.run {
            // The question may still be open over this screen, if it was turned.
            lifecycle.withResumed {}
            if (!wasAsked) {
                wasAsked = true
                rights.ask(Right.NEARBY)
            }
            session.scope.launch { LocalNetwork.listen(context) }
            try {
                session.ask { it.join(read.text, read.relay, defaultName(context), deviceKind(context)) }
            } finally {
                code.value = null
                wasAsked = false
            }
        }
    }
    return remember(action, code) { Joiner(action, code) }
}
