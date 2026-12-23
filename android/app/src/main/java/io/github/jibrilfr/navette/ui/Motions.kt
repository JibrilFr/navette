package io.github.jibrilfr.navette.ui

import android.util.DisplayMetrics
import androidx.activity.BackEventCompat
import androidx.compose.animation.ContentTransform
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.FiniteAnimationSpec
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.material3.MotionScheme
import androidx.compose.ui.unit.IntOffset

/**
 * How a screen replaces another. The first one is gone before the next one appears: their texts are never read one over
 * the other.
 */
internal class Motions(
    private val scheme: MotionScheme,
    private val display: DisplayMetrics,
) {
    /** [edge] is where the finger of the person started, if they go back with a gesture. */
    fun between(
        edge: Int?,
        isForward: Boolean,
    ): ContentTransform = if (edge == null) byItself(isForward) else followingFinger(edge)

    private fun byItself(isForward: Boolean): ContentTransform {
        val spring: FiniteAnimationSpec<IntOffset> = scheme.defaultSpatialSpec()
        val way = (if (isForward) SLIDE else -SLIDE) * display.density
        val enter = slideInHorizontally(spring) { way.toInt() } + fadeIn(tween(IN, OUT))
        val exit = slideOutHorizontally(spring) { -way.toInt() } + fadeOut(tween(OUT, easing = LinearEasing))
        return ContentTransform(enter, exit, sizeTransform = null)
    }

    /** The values that Google gives for the predictive back between two whole screens. */
    private fun followingFinger(edge: Int): ContentTransform {
        val way =
            when (edge) {
                BackEventCompat.EDGE_LEFT -> 1
                BackEventCompat.EDGE_RIGHT -> -1
                else -> 0
            }
        val hidden = (GESTURE * GONE).toInt()
        val exit =
            scaleOut(tween(GESTURE, easing = LinearEasing), LEAVING) +
                slideOutHorizontally(tween(GESTURE, easing = LinearEasing)) { way * shift(it) } +
                fadeOut(tween(hidden, easing = LinearEasing))
        val enter =
            scaleIn(tween(GESTURE, easing = LinearEasing), COMING) +
                fadeIn(tween(GESTURE - hidden, hidden, LinearEasing))
        return ContentTransform(enter, exit, sizeTransform = null)
    }

    private fun shift(width: Int) = (width / SHIFT - MARGIN * display.density).toInt()

    companion object {
        /** Fast at first, so that the person sees at once that the screen follows. */
        private val following = CubicBezierEasing(.1f, .1f, 0f, 1f)

        /** How far the screens are, for a finger that did this part of the way. */
        fun followed(progress: Float) = following.transform(progress.coerceIn(0f, 1f))

        /** In dp. */
        private const val SLIDE = 32
        private const val MARGIN = 8
        private const val SHIFT = 20

        /** In milliseconds. */
        private const val OUT = 90
        private const val IN = 210
        private const val GESTURE = 300

        /** The part of the way after which the screen that leaves cannot be seen anymore. */
        private const val GONE = .35f
        private const val LEAVING = .9f
        private const val COMING = 1.1f
    }
}
