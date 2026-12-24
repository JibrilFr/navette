package io.github.jibrilfr.navette.ui

import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.core.content.edit
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.platform.Right
import kotlinx.coroutines.launch

/**
 * The permission that the home screen asks for, if any: only one at a time, starting with what nothing works without.
 * [isLocal] is for a network without a relay.
 */
internal fun rightToOffer(
    isLocal: Boolean,
    missing: Set<Right>,
    postponed: Set<Right>,
): Right? =
    when {
        isLocal && Right.NEARBY in missing -> Right.NEARBY
        Right.NOTIFICATIONS in missing && Right.NOTIFICATIONS !in postponed -> Right.NOTIFICATIONS
        Right.NEARBY in missing && Right.NEARBY !in postponed -> Right.NEARBY
        else -> null
    }

/**
 * Under the title of the home screen: what the person can allow so that everything works. [content] is for when there
 * is nothing to allow.
 */
@Composable
fun HomeRight(
    rights: Rights,
    isLocal: Boolean,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit = {},
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val kept = remember(context) { context.getSharedPreferences("postponed", Context.MODE_PRIVATE) }
    val offered = listOf(Right.NOTIFICATIONS, Right.NEARBY)
    var postponed by remember { mutableStateOf(offered.filter { kept.getBoolean(it.name, false) }.toSet()) }
    val missing = offered.filterNot(rights::isGranted).toSet()
    val right = rightToOffer(isLocal, missing, postponed)
    if (right == null) {
        content()
        return
    }
    val isNeeded = isLocal && right == Right.NEARBY
    val onLater = {
        kept.edit { putBoolean(right.name, true) }
        postponed = postponed + right
    }
    val text =
        when {
            isNeeded -> R.string.nearby_needed
            right == Right.NEARBY -> R.string.nearby_useful
            else -> R.string.notifications_refused
        }
    RightNotice(text, { scope.launch { rights.allow(right) } }, modifier, onLater.takeIf { !isNeeded })
}

/** This app has a more recent relay. */
@Composable
internal fun RelayNotice(actions: HomeActions) =
    ActionNotice(
        stringResource(R.string.relay_old),
        stringResource(R.string.update),
        actions.onUpdateRelay,
        other = stringResource(R.string.not_now),
        onOther = actions.onCloseRelay,
    )
