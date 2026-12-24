package io.github.jibrilfr.navette.ui

import androidx.annotation.DrawableRes
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.platform.ShareTargets
import kotlin.math.atan2

/** Two devices that were just linked: the keys went from one to the other, and the shuttle with them, once. */
@Composable
fun LinkedDevices(
    other: Device?,
    modifier: Modifier = Modifier,
) {
    val palette = LocalPalette.current
    val shuttle = painterResource(R.drawable.shuttle)
    var wasSeen by rememberSaveable { mutableStateOf(false) }
    val way = remember { Animatable(if (wasSeen) 1f else 0f) }
    val check = remember { Animatable(if (wasSeen) 1f else 0f) }
    LaunchedEffect(Unit) {
        way.animateTo(1f, tween(FLIGHT, START, FastOutSlowInEasing))
        wasSeen = true
        check.animateTo(1f, spring(Spring.DampingRatioMediumBouncy, Spring.StiffnessMedium))
    }
    // The text next to it says the same thing.
    Box(modifier.fillMaxWidth().clearAndSetSemantics {}, Alignment.TopCenter) {
        Box(Modifier.width(width)) {
            Canvas(Modifier.matchParentSize()) {
                drawWay(way.value, palette.line, palette.connected)
                if (way.value < 1f) drawShuttle(shuttle, way.value)
            }
            Side(
                other?.let { ShareTargets.icon(it.kind) } ?: R.drawable.ic_device,
                other?.shownName(),
                Alignment.TopStart,
            )
            Side(ShareTargets.icon(deviceKind(LocalContext.current)), null, Alignment.TopEnd)
            val badge =
                Modifier.align(Alignment.TopCenter).offset(y = middle - rise - badgeSize / 2).graphicsLayer {
                    scaleX = check.value
                    scaleY = check.value
                }
            Box(badge.size(badgeSize).background(palette.connected, CircleShape), Alignment.Center) {
                Icon(painterResource(R.drawable.ic_check), null, Modifier.size(20.dp), palette.background)
            }
        }
    }
}

@Composable
private fun BoxScope.Side(
    @DrawableRes icon: Int,
    name: String?,
    place: Alignment,
) = Column(
    Modifier.align(place).padding(top = middle - tile / 2).width(side),
    Arrangement.spacedBy(6.dp),
    Alignment.CenterHorizontally,
) {
    IconTile(icon)
    if (name != null) {
        Text(
            name,
            color = LocalPalette.current.soft,
            overflow = TextOverflow.Ellipsis,
            textAlign = TextAlign.Center,
            maxLines = 1,
            style = MaterialTheme.typography.bodySmall,
        )
    }
}

/** The way from one device to the other bends up. */
private fun DrawScope.pointAt(part: Float): Offset {
    val start = side.toPx() / 2
    // 1 in the middle, 0 at both ends.
    val height = 1 - (2 * part - 1) * (2 * part - 1)
    return Offset(start + (size.width - 2 * start) * part, (middle - rise * height).toPx())
}

private fun DrawScope.drawWay(
    part: Float,
    ahead: Color,
    done: Color,
) {
    val stroke = Stroke(2.dp.toPx(), cap = StrokeCap.Round)
    drawPath(way(0f, 1f), ahead, style = stroke)
    if (part > 0f) drawPath(way(0f, part), done, style = stroke)
}

private fun DrawScope.way(
    from: Float,
    to: Float,
) = Path().apply {
    val start = pointAt(from)
    moveTo(start.x, start.y)
    for (step in 1..STEPS) {
        val point = pointAt(from + (to - from) * step / STEPS)
        lineTo(point.x, point.y)
    }
}

private fun DrawScope.drawShuttle(
    shuttle: Painter,
    part: Float,
) {
    val place = pointAt(part)
    val next = pointAt(part + NEAR)
    // The shuttle of the picture points up.
    val angle = Math.toDegrees(atan2(next.x - place.x, place.y - next.y).toDouble()).toFloat()
    // It must not stick out of the devices when it leaves and when it arrives.
    val outside = (minOf(part, 1 - part) / OUTSIDE).coerceIn(0f, 1f)
    val length = shuttleSize.toPx() * (INSIDE + (1 - INSIDE) * outside)
    translate(place.x, place.y) {
        rotate(angle, Offset.Zero) {
            translate(-length / 2, -length / 2) { with(shuttle) { draw(Size(length, length)) } }
        }
    }
}

private val width = 300.dp
private val side = 110.dp
private val tile = 46.dp
private val middle = 64.dp
private val rise = 34.dp
private val badgeSize = 32.dp
private val shuttleSize = 44.dp
private const val STEPS = 32
private const val NEAR = .02f

/** The size of the shuttle inside a device, and the part of the way after which it has its whole size. */
private const val INSIDE = .5f
private const val OUTSIDE = .2f

/** In milliseconds. The first screen must have left before the shuttle does. */
private const val START = 250
private const val FLIGHT = 900
