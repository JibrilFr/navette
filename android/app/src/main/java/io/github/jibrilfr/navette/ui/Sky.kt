package io.github.jibrilfr.navette.ui

import android.app.Activity
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import androidx.core.view.WindowCompat
import io.github.jibrilfr.navette.R

private class Star(
    val x: Float,
    val y: Float,
    val radius: Float,
    val alpha: Float,
)

private val stars =
    listOf(
        Star(.12f, .30f, 1.4f, .7f),
        Star(.30f, .27f, 1f, .5f),
        Star(.55f, .24f, 1.2f, .6f),
        Star(.82f, .26f, 1.5f, .8f),
        Star(.93f, .38f, 1.1f, .6f),
        Star(.20f, .44f, 1.1f, .6f),
        Star(.50f, .33f, 1f, .5f),
        Star(.90f, .58f, 1f, .5f),
    )

/** The shuttle of the icon, that leaves at dawn. */
@Composable
fun Sky(modifier: Modifier = Modifier) {
    val palette = LocalPalette.current
    val shuttle = painterResource(R.drawable.shuttle)
    LightStatusBar()
    Canvas(modifier) {
        val end = Offset(size.width * HORIZON, 0f)
        drawRect(Brush.linearGradient(palette.sky, Offset(0f, size.height), end))
        for (star in stars) {
            val center = Offset(star.x * size.width, star.y * size.height)
            drawCircle(Color.White, star.radius.dp.toPx(), center, star.alpha)
        }
        drawGlow(palette.glow)
        translate(size.width - shuttleRight.toPx(), size.height * SHUTTLE_HEIGHT) {
            rotate(SHUTTLE_ANGLE, Offset.Zero) {
                drawTrail(palette)
                val side = shuttleSize.toPx()
                translate(-side / 2, -side / 2) { with(shuttle) { draw(Size(side, side)) } }
            }
        }
    }
}

/** The sky is dark in both themes: the time and the icons of Android must be light over it. */
@Composable
private fun LightStatusBar() {
    val view = LocalView.current
    val isDark = isSystemInDarkTheme()
    DisposableEffect(view, isDark) {
        val bars = (view.context as? Activity)?.window?.let { WindowCompat.getInsetsController(it, view) }
        bars?.isAppearanceLightStatusBars = false
        onDispose { bars?.isAppearanceLightStatusBars = !isDark }
    }
}

private const val SHUTTLE_ANGLE = 48f
private val shuttleRight = 94.dp
private val shuttleSize = 128.dp
private const val SHUTTLE_HEIGHT = .53f
private const val HORIZON = .75f

/** Where the sun rises, and how far it lights the sky, as parts of its size. */
private object Glow {
    const val X = .12f
    const val Y = 1.12f
    const val WIDTH = .62f
    const val HEIGHT = .7f
}

/** Where the flame ends in the trail. */
private const val FLAME = .35f
private const val TRAIL_ALPHA = .9f
private const val GLOW_ALPHA = .85f

private fun DrawScope.drawGlow(color: Color) {
    val center = Offset(size.width * Glow.X, size.height * Glow.Y)
    val radius = size.width * Glow.WIDTH
    scale(1f, size.height * Glow.HEIGHT / radius, center) {
        drawCircle(
            Brush.radialGradient(listOf(color.copy(alpha = GLOW_ALPHA), color.copy(alpha = 0f)), center, radius),
            radius,
            center,
        )
    }
}

private fun DrawScope.drawTrail(palette: Palette) {
    val unit = .5f.dp.toPx()
    val trail =
        Path().apply {
            moveTo(-20 * unit, 104 * unit)
            cubicTo(-26 * unit, 190 * unit, -9 * unit, 300 * unit, 0f, 420 * unit)
            cubicTo(9 * unit, 300 * unit, 26 * unit, 190 * unit, 20 * unit, 104 * unit)
            close()
        }
    val colors = arrayOf(0f to Color(0xFFFFF3CF), FLAME to palette.glow, 1f to palette.sky.first().copy(alpha = 0f))
    drawPath(trail, Brush.verticalGradient(*colors, startY = 104 * unit, endY = 420 * unit), TRAIL_ALPHA)
}
