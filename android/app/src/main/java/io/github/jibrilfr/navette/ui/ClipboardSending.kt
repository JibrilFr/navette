package io.github.jibrilfr.navette.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.core.Delivery
import io.github.jibrilfr.navette.follow
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.transformLatest
import kotlinx.coroutines.launch
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds

/** Says for a moment, on the button that sent it, how far the clipboard went. */
@Stable
class ClipboardSending(
    private val session: Session,
    private val scope: CoroutineScope,
) {
    /** What the button says instead of its own name, if there is something to say. */
    var delivery by mutableStateOf<Delivery?>(null)
        private set
    private var following: Job? = null

    /** Only the last one: what was sent before is in the list of the exchanges. */
    fun follow(exchange: String) {
        following?.cancel()
        delivery = null
        following = scope.launch { session.follow(listOf(exchange)).forAMoment().collect { delivery = it } }
    }
}

/**
 * Each state stays long enough to be read, then leaves its place. The way there is only told if it lasts: most of the
 * time, it arrives at once.
 */
@OptIn(ExperimentalCoroutinesApi::class)
internal fun Flow<Delivery>.forAMoment(): Flow<Delivery?> =
    transformLatest {
        if (it is Delivery.Sending) {
            delay(PATIENCE)
            emit(it)
        } else {
            emit(it.takeIf { state -> state != Delivery.Unknown })
            delay(if (it == Delivery.Arrived) SHORT else LONG)
            emit(null)
        }
    }

private val PATIENCE = 400.milliseconds
private val SHORT = 2.seconds
private val LONG = 5.seconds

@Composable
fun rememberClipboardSending(session: Session): ClipboardSending {
    val scope = rememberCoroutineScope()
    return remember(session, scope) { ClipboardSending(session, scope) }
}
