package io.github.jibrilfr.navette.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.res.stringResource
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.Delivery
import io.github.jibrilfr.navette.core.Exchange
import kotlinx.coroutines.delay
import kotlin.time.Duration.Companion.seconds

/** Opens the recent exchanges. It says for a moment what just arrived, or what the last thing sent still waits for. */
@Composable
fun RecentRow(
    last: Exchange?,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var seen by rememberSaveable { mutableStateOf(last?.id) }
    var isFresh by remember { mutableStateOf(false) }
    val scale = remember { Animatable(1f) }
    LaunchedEffect(last?.id) {
        isFresh = last != null && last.id != seen && !last.isSent
        seen = last?.id
        if (!isFresh) return@LaunchedEffect
        scale.animateTo(GROWN, tween(GROWING))
        scale.animateTo(1f, spring(Spring.DampingRatioMediumBouncy, Spring.StiffnessMediumLow))
        delay(LONG)
        isFresh = false
    }
    LinkRow(
        stringResource(R.string.recent_exchanges),
        R.drawable.ic_recent,
        onClick,
        modifier,
        detail =
            when {
                last == null -> null

                isFresh -> stringResource(R.string.just_now_from, last.device.ifEmpty { nameless() })

                // What is on its way arrives before anyone could read it here.
                last.delivery is Delivery.Waiting -> last.delivery.read()

                else -> null
            },
        iconModifier =
            Modifier.graphicsLayer {
                scaleX = scale.value
                scaleY = scale.value
            },
    )
}

@Composable
private fun nameless() = stringResource(R.string.device_without_name)

private const val GROWN = 1.2f
private const val GROWING = 160
private val LONG = 4.seconds
