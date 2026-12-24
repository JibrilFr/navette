package io.github.jibrilfr.navette.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import io.github.jibrilfr.navette.core.Delivery
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.LinkState
import io.github.jibrilfr.navette.core.Network
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch

/** How strong the flame of the shuttle is: it says whether something can leave. */
enum class Flame(
    internal val strength: Float,
) {
    /** Without a connection. */
    OFF(0f),

    /** Connected, but every device is away. */
    SMALL(LOW),

    /** At least one device is there. */
    FULL(1f),
}

private const val LOW = .3f

internal fun flameOf(network: Network): Flame =
    when {
        network.devices.any { it.isConnected && !it.isThis } -> Flame.FULL
        network.link == LinkState.Connected || network.link == LinkState.Local -> Flame.SMALL
        else -> Flame.OFF
    }

/** What the shuttle does while something is on its way. */
internal enum class Move { FLY, PREPARE }

/**
 * The shuttle of the sky. It only moves when something goes from one device to another, and never makes anyone wait: it
 * is only drawn.
 */
@Stable
class Shuttle(
    private val scope: CoroutineScope,
) {
    /** How far it is from its place along its way, in dp. */
    internal val way = Animatable(0f)

    /** What is added to its flame. */
    internal val boost = Animatable(0f)

    /** It cannot be seen while it goes back under the sky. */
    internal var alpha by mutableFloatStateOf(1f)
        private set
    private var moving: Job? = null

    /** Follows one thing: the shuttle leaves once for it, when it really leaves. */
    internal fun newTrip() = Trip(::move)

    private fun move(move: Move) {
        moving?.cancel()
        moving =
            scope.launch {
                alpha = 1f
                if (move == Move.FLY) fly() else prepare()
            }
    }

    private suspend fun fly() =
        coroutineScope {
            way.animateTo(-PULL, tween(PULL_TIME, easing = FastOutSlowInEasing))
            launch { boost.animateTo(1f, tween(FLIGHT_TIME)) }
            way.animateTo(AWAY, tween(FLIGHT_TIME, easing = leaving))
            way.snapTo(-BEHIND)
            boost.snapTo(0f)
            launch { Animatable(0f).animateTo(1f, tween(APPEARING)) { alpha = value } }
            way.animateTo(0f, spring(Spring.DampingRatioNoBouncy, Spring.StiffnessLow))
        }

    /** Nobody is there to receive: it is ready to leave, and stays. */
    private suspend fun prepare() =
        coroutineScope {
            launch {
                boost.animateTo(READY, tween(PREPARING, easing = FastOutSlowInEasing))
                boost.animateTo(0f, tween(CALMING, easing = FastOutSlowInEasing))
            }
            way.animateTo(-PULL, tween(PREPARING, easing = FastOutSlowInEasing))
            way.animateTo(0f, spring(Spring.DampingRatioLowBouncy, Spring.StiffnessLow))
        }

    private companion object {
        val leaving = CubicBezierEasing(.5f, 0f, .9f, .6f)

        /** In dp. */
        const val PULL = 7f
        const val AWAY = 260f

        /** From farther, it would cross the title. */
        const val BEHIND = 20f

        /** In milliseconds. */
        const val PULL_TIME = 110
        const val FLIGHT_TIME = 380
        const val APPEARING = 200
        const val PREPARING = 220
        const val CALMING = 500
        const val READY = .5f
    }
}

/** What the shuttle does for one thing that was sent. */
internal class Trip(
    private val move: (Move) -> Unit,
) {
    private var hasLeft = false
    private var isReady = false

    fun at(delivery: Delivery) {
        when (delivery) {
            is Delivery.Sending, Delivery.Arrived -> {
                if (!hasLeft) move(Move.FLY)
                hasLeft = true
            }

            is Delivery.Waiting -> {
                if (!isReady && !hasLeft) move(Move.PREPARE)
                isReady = true
            }

            else -> {}
        }
    }
}

@Composable
fun rememberShuttle(): Shuttle {
    val scope = rememberCoroutineScope()
    return remember(scope) { Shuttle(scope) }
}
