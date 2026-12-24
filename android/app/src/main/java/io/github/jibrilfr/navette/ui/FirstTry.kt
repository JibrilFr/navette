package io.github.jibrilfr.navette.ui

import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.edit
import io.github.jibrilfr.navette.core.Delivery
import io.github.jibrilfr.navette.core.Exchange
import io.github.jibrilfr.navette.core.Pairing

/** Once in the life of the app, after the first devices are linked, it shows how to send something. */
@Stable
class FirstTry(
    context: Context,
) {
    private val kept = context.getSharedPreferences("first-try", Context.MODE_PRIVATE)
    var isPending by mutableStateOf(kept.getBoolean(PENDING, false))
        private set

    fun linked(isFirst: Boolean) {
        if (!kept.contains(PENDING)) set(isFirst)
    }

    /** It worked, or the person does not want it. */
    fun end() = set(false)

    private fun set(isPending: Boolean) {
        this.isPending = isPending
        kept.edit { putBoolean(PENDING, isPending) }
    }

    private companion object {
        const val PENDING = "pending"
    }
}

@Composable
internal fun rememberFirstTry(
    view: View,
    screen: String,
): FirstTry {
    val context = LocalContext.current
    val firstTry = remember(context) { FirstTry(context) }
    val isLinked = view.pairing == Pairing.Done
    LaunchedEffect(firstTry, isLinked) {
        val devices = view.network?.devices.orEmpty()
        if (isLinked) firstTry.linked(isFirstLink(screen in JOIN_SCREENS, devices.size))
    }
    return firstTry
}

/** Someone who adds one more device to those they already use does not need to be shown. */
internal fun isFirstLink(
    hasJoined: Boolean,
    devices: Int,
) = hasJoined || devices <= PAIR

/** What this device sent last, if it arrived. */
internal fun arrived(last: Exchange?): Exchange? = last?.takeIf { it.isSent && it.delivery == Delivery.Arrived }

private const val PAIR = 2
