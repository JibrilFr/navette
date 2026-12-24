package io.github.jibrilfr.navette.ui

import android.animation.ValueAnimator
import androidx.activity.compose.BackHandler
import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.SharedTransitionLayout
import androidx.compose.animation.core.SeekableTransitionState
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.rememberTransition
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch

/** What moves while the person goes back with a finger. */
@Stable
private class Gesture {
    /** The edge of the screen where the finger started. It is null when a screen moves by itself. */
    var edge by mutableStateOf<Int?>(null)
    var isHeld by mutableStateOf(false)
}

/**
 * Shows one screen, and moves to the next one. The way back follows the finger, until the person lets go.
 *
 * [previous] is where the way back leads. When it is null, Android decides. [onShow] is given the screen that is seen
 * best, while one replaces the other.
 */
@Composable
internal fun Stage(
    current: String,
    previous: String?,
    onBack: () -> Unit,
    onShow: (screen: String) -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable (screen: String, passage: Passage) -> Unit,
) {
    val state = remember { SeekableTransitionState(current) }
    val transition = rememberTransition(state)
    val kept = rememberSaveableStateHolder()
    val gesture = remember { Gesture() }
    val motions = Motions(MaterialTheme.motionScheme, LocalResources.current.displayMetrics)
    val cancelling = MaterialTheme.motionScheme.fastSpatialSpec<Float>()
    BackGesture(state, gesture, previous, onBack)
    LaunchedEffect(current, gesture.isHeld) {
        if (gesture.isHeld) return@LaunchedEffect
        val last = state.currentState
        if (last != current) {
            if (state.targetState != current) state.prepare(current)
            state.animateTo(current)
            // Coming back to a screen shows it as it was. Opening it again starts it afresh.
            if (depth(current) <= depth(last)) kept.removeState(last)
        } else if (state.fraction > 0) {
            coroutineScope {
                animate(state.fraction, 0f, animationSpec = cancelling) { fraction, _ ->
                    launch { state.seekTo(fraction.coerceIn(0f, 1f)) }
                }
            }
            state.snapTo(current)
        }
        gesture.edge = null
    }
    val show by rememberUpdatedState(onShow)
    LaunchedEffect(state) {
        // The one that the person sees best.
        snapshotFlow { if (state.fraction > HALF) state.targetState else state.currentState }.collect { show(it) }
    }
    SharedTransitionLayout(modifier) {
        transition.AnimatedContent(
            transitionSpec = { motions.between(gesture.edge, depth(targetState) > depth(initialState)) },
        ) { screen ->
            val passage = Passage(this@SharedTransitionLayout, this)
            kept.SaveableStateProvider(screen) { content(screen, passage) }
        }
    }
}

/**
 * Puts the next screen in place before anything moves. Its first frame is the longest one: the clock would run
 * meanwhile, and the screens would jump.
 */
private suspend fun SeekableTransitionState<String>.prepare(screen: String) {
    seekTo(0f, screen)
    repeat(FIRST_FRAMES) { withFrameNanos {} }
}

private const val FIRST_FRAMES = 2

/** From there, more of the next screen is seen than of the one that leaves. */
private const val HALF = .2f

@Composable
private fun BackGesture(
    state: SeekableTransitionState<String>,
    gesture: Gesture,
    previous: String?,
    onBack: () -> Unit,
) {
    // Without animations, nothing follows the finger: the previous screen comes at once.
    if (!ValueAnimator.areAnimatorsEnabled()) {
        BackHandler(previous != null, onBack)
        return
    }
    PredictiveBackHandler(previous != null) { events ->
        try {
            events.collect { event ->
                gesture.edge = event.swipeEdge
                gesture.isHeld = true
                if (previous != null) state.seekTo(Motions.followed(event.progress), previous)
            }
            onBack()
        } catch (_: CancellationException) {
            // The person changed their mind: the screen goes back to its place.
        } finally {
            gesture.isHeld = false
        }
    }
}

/** A screen that leaves keeps saying what it said. */
@Composable
internal fun <T> rememberWhile(
    isCurrent: Boolean,
    value: T,
): T {
    val kept = remember { Kept(value) }
    if (isCurrent) kept.value = value
    return kept.value
}

private class Kept<T>(
    var value: T,
)
