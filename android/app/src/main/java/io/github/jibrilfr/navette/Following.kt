package io.github.jibrilfr.navette

import io.github.jibrilfr.navette.core.Delivery
import io.github.jibrilfr.navette.core.LinkState
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.flow.transformWhile
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds

/** Nothing more can happen to it. */
val Delivery.isOver: Boolean get() = this !is Delivery.Sending && this !is Delivery.Waiting

/** How far things that were sent together go, until all of them are over. */
fun Session.follow(exchanges: List<String>): Flow<Delivery> {
    if (exchanges.isEmpty()) return flowOf(Delivery.Unknown)
    val each =
        exchanges.map { id ->
            turns.map { ask { core -> core.exchange(id) }?.delivery ?: Delivery.Unknown }.untilOver()
        }
    return combine(each) { together(it.asList()) }.distinctUntilChanged()
}

/** What can be said at once: a small thing arrives before anyone could read that it is on its way. */
suspend fun Session.outcome(exchanges: List<String>): Delivery {
    val link =
        shown.value.state
            ?.network
            ?.link
    // The app may have been started only for this.
    val isStarting = link == null || link == LinkState.Connecting
    var last: Delivery = Delivery.Unknown
    withTimeoutOrNull(if (isStarting) START else MOMENT) {
        follow(exchanges).onEach { last = it }.first { it.canBeTold(isStarting) }
    }
    return last
}

/** While the app starts, every device seems to be away: it is too early to say that something waits for one. */
internal fun Delivery.canBeTold(isStarting: Boolean) = isOver || (this is Delivery.Waiting && !isStarting)

internal fun Flow<Delivery>.untilOver(): Flow<Delivery> =
    distinctUntilChanged().transformWhile {
        emit(it)
        !it.isOver
    }

/** One state for several things: first what went wrong, then what is still awaited. */
internal fun together(deliveries: List<Delivery>): Delivery {
    val missed = deliveries.filterIsInstance<Delivery.Missed>()
    val refused = deliveries.filterIsInstance<Delivery.Refused>()
    val sending = deliveries.filterIsInstance<Delivery.Sending>()
    val waiting = deliveries.filterIsInstance<Delivery.Waiting>()
    return when {
        missed.isNotEmpty() -> Delivery.Missed(missed.names { it.devices }, missed.all(Delivery.Missed::canResend))
        refused.isNotEmpty() -> Delivery.Refused(refused.names { it.devices })
        sending.isNotEmpty() -> Delivery.Sending(sending.names { it.devices })
        waiting.isNotEmpty() -> Delivery.Waiting(waiting.names { it.devices }, waiting.all(Delivery.Waiting::isStored))
        else -> deliveries.firstOrNull { it == Delivery.Arrived } ?: deliveries.firstOrNull() ?: Delivery.Unknown
    }
}

private fun <T> List<T>.names(devices: (T) -> List<String>) = flatMap(devices).distinct()

private val MOMENT = 1200.milliseconds
private val START = 4.seconds
