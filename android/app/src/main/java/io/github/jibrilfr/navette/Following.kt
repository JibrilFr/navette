package io.github.jibrilfr.navette

import io.github.jibrilfr.navette.core.Delivery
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
    var last: Delivery = Delivery.Unknown
    withTimeoutOrNull(MOMENT) { follow(exchanges).onEach { last = it }.first { it !is Delivery.Sending } }
    return last
}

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
