package io.github.jibrilfr.navette.ui

import android.content.Context
import android.os.SystemClock
import androidx.annotation.StringRes
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.core.content.edit
import androidx.lifecycle.compose.LifecycleStartEffect
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.platform.Access
import io.github.jibrilfr.navette.platform.Right
import kotlinx.coroutines.launch

/** What the app remembers of its windows. */
private class Windows(
    private val context: Context,
) {
    private val kept = context.getSharedPreferences("notifications", Context.MODE_PRIVATE)
    var wasAsked by mutableStateOf(kept.getBoolean(ASKED, false))
        private set
    var wasOffered by mutableStateOf(kept.getBoolean(OFFERED, false))
        private set
    var isShown by mutableStateOf(false)
        private set
    var wasSeenBefore by mutableStateOf(false)
        private set

    fun start() {
        isShown = isConnectionShown(context)
        if (isNewOpening(leftAt, SystemClock.elapsedRealtime())) isSeenBefore = kept.getBoolean(SEEN, false)
        wasSeenBefore = isSeenBefore
    }

    fun stop() {
        leftAt = SystemClock.elapsedRealtime()
        if (isConnectionShown(context)) kept.edit { putBoolean(SEEN, true) }
    }

    fun asked() {
        wasAsked = true
        kept.edit { putBoolean(ASKED, true) }
    }

    fun offered() {
        wasOffered = true
        kept.edit { putBoolean(OFFERED, true) }
    }

    private companion object {
        const val ASKED = "asked"
        const val OFFERED = "hiding-offered"
        const val SEEN = "connection-seen"

        /** Since the app was started. */
        var leftAt: Long? = null
        var isSeenBefore = false
    }
}

@Composable
fun HomeWindows(rights: Rights) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val windows = remember(context) { Windows(context) }
    LifecycleStartEffect(windows) {
        windows.start()
        onStopOrDispose { windows.stop() }
    }
    val canAsk = rights.access(Right.NOTIFICATIONS) == Access.CAN_ASK
    val isShown = windows.isShown
    when (homeWindow(canAsk, windows.wasAsked, isShown, windows.wasSeenBefore, windows.wasOffered)) {
        HomeWindow.NONE -> {}

        HomeWindow.NOTIFICATIONS -> {
            Choice(R.string.notice_title, R.string.notice_text, R.string.notice_allow, null) { isAccepted ->
                windows.asked()
                if (isAccepted) scope.launch { rights.ask(Right.NOTIFICATIONS) }
            }
        }

        HomeWindow.HIDING -> {
            Choice(R.string.hide_title, R.string.hide_text, R.string.hide_open, R.string.hide_keep) { isAccepted ->
                windows.offered()
                if (isAccepted) openConnectionSettings(context)
            }
        }
    }
}

@Composable
private fun Choice(
    @StringRes title: Int,
    @StringRes text: Int,
    @StringRes accept: Int,
    @StringRes refuse: Int?,
    onChoice: (isAccepted: Boolean) -> Unit,
) {
    val ink = LocalPalette.current.ink
    AlertDialog(
        { onChoice(false) },
        { TextButton({ onChoice(true) }) { Text(stringResource(accept), color = ink) } },
        dismissButton = refuse?.let { { TextButton({ onChoice(false) }) { Text(stringResource(it), color = ink) } } },
        title = { Text(stringResource(title)) },
        text = { Text(stringResource(text)) },
        containerColor = LocalPalette.current.surface,
    )
}
