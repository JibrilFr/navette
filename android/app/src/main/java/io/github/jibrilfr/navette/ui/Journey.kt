package io.github.jibrilfr.navette.ui

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.core.Delivery
import io.github.jibrilfr.navette.follow
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.flow.transformLatest
import kotlinx.coroutines.launch
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds

/** Follows what a button sent, so that the button can say how far it went. */
@Stable
class Journey(
    private val session: Session,
    private val scope: CoroutineScope,
    private val shuttle: Shuttle,
) {
    /** What the button says instead of its own name, if there is something to say. */
    var delivery by mutableStateOf<Delivery?>(null)
        private set
    private var following: Job? = null
    private var followed = emptyList<String>()

    fun has(exchange: String) = exchange in followed

    /** Only the last one: what was sent before is in the list of the exchanges. */
    fun follow(exchanges: List<String>) {
        following?.cancel()
        followed = exchanges
        delivery = null
        val trip = shuttle.newTrip()
        val states = session.follow(exchanges).onEach(trip::at)
        following = scope.launch { states.forAMoment().collect { delivery = it } }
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
