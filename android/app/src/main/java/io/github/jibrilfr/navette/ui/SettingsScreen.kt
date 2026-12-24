package io.github.jibrilfr.navette.ui

import android.os.Build
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.jibrilfr.navette.BuildConfig
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.Network
import io.github.jibrilfr.navette.platform.Right
import kotlinx.coroutines.launch

@Composable
internal fun SettingsScreen(
    kit: Kit,
    network: Network,
    onPhone: () -> Unit,
    onUpdateRelay: () -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val action = rememberAction()
    val news by kit.session.relayCare.news
        .collectAsStateWithLifecycle()
    var isLeaving by remember { mutableStateOf(false) }
    Page(stringResource(R.string.settings), onBack, modifier) {
        BackgroundNotice()
        RefusedRights(kit.rights)
        Frame {
            LinkRow(
                stringResource(R.string.with_computers),
                R.drawable.ic_desktop,
                onPhone,
                detail = stringResource(R.string.with_computers_detail),
            )
        }
        Frame {
            LinkRow(
                stringResource(R.string.hide_notification),
                R.drawable.ic_settings,
                { openConnectionSettings(context) },
                detail = stringResource(R.string.hide_notification_detail),
            )
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                SwitchRow(
                    R.string.system_colors,
                    R.string.system_colors_detail,
                    kit.usesSystemColors,
                    onChange = kit.onSystemColors,
                )
            }
        }
        LinkSettings()
        UpdateSettings(kit.session.updates)
        network.relay?.let {
            Text(stringResource(R.string.create_title), style = MaterialTheme.typography.titleSmall)
            Text(it, color = LocalPalette.current.soft, style = MaterialTheme.typography.bodyMedium)
            if (news.isOld(it)) {
                MainButton(stringResource(R.string.relay_update_title), onUpdateRelay, isMain = false)
            }
        }
        FailureNotice(action.failure)
        MainButton(
            stringResource(R.string.leave),
            { isLeaving = true },
            icon = R.drawable.ic_delete,
            isMain = false,
            isBusy = action.isRunning,
        )
        Text(
            stringResource(R.string.version, BuildConfig.VERSION_NAME),
            color = LocalPalette.current.soft,
            style = MaterialTheme.typography.bodySmall,
        )
    }
    if (isLeaving) {
        Confirmation(
            stringResource(R.string.leave_title),
            stringResource(R.string.leave_text),
            stringResource(R.string.leave),
            { isLeaving = false },
            {
                action.run { kit.session.leave() }
            },
        )
    }
}

/** What the person did not allow: they can change their mind here, even if they do not want to see it at home. */
@Composable
private fun RefusedRights(rights: Rights) {
    val scope = rememberCoroutineScope()
    val refused = listOf(Right.NOTIFICATIONS, Right.NEARBY).filterNot(rights::isGranted)
    if (refused.isEmpty()) return
    Frame {
        refused.forEach { right ->
            val isNotifications = right == Right.NOTIFICATIONS
            val title = if (isNotifications) R.string.notifications else R.string.nearby_devices
            val detail = if (isNotifications) R.string.notifications_refused else R.string.nearby_useful
            val icon = if (isNotifications) R.drawable.ic_stat_navette else R.drawable.ic_device
            val onClick: () -> Unit = { scope.launch { rights.allow(right) } }
            LinkRow(stringResource(title), icon, onClick, detail = stringResource(detail))
        }
    }
}

/** Shows what the person can do so that the app still receives when it is closed. */
@Composable
fun BackgroundNotice(modifier: Modifier = Modifier) {
    val context = LocalContext.current
    var checks by remember { mutableIntStateOf(0) }
    LifecycleResumeEffect(Unit) {
        checks++
        onPauseOrDispose {}
    }
    val text =
        when (remember(checks) { background(context) }) {
            Background.FREE -> R.string.background_free
            Background.LIMITED -> R.string.background_limited
            Background.FORBIDDEN -> R.string.background_forbidden
        }
    val isFree = text == R.string.background_free
    val onClick =
        if (isFree) {
            null
        } else {
            fun() = allowBackground(context)
        }
    Notice(stringResource(text), modifier, isProblem = text == R.string.background_forbidden, onClick = onClick)
}
