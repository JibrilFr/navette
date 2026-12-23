package io.github.jibrilfr.navette.ui

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.material3.HorizontalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.phone.Calls
import io.github.jibrilfr.navette.phone.PhoneLink
import io.github.jibrilfr.navette.phone.canReadNotifications
import io.github.jibrilfr.navette.phone.notificationListener

/** What this phone does with the computers. Each function is off at first, and asks for its own permission. */
@Composable
fun PhoneScreen(
    link: PhoneLink,
    onApps: () -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val choices by link.store.choices.collectAsStateWithLifecycle()
    // The person comes back from the settings of Android.
    var checks by remember { mutableIntStateOf(0) }
    LifecycleResumeEffect(link) {
        checks++
        link.resume()
        onPauseOrDispose {}
    }
    val hearsCalls = remember(checks) { Calls.isAllowed(context) }
    val readsNotifications = remember(checks) { canReadNotifications(context) }
    val askCalls =
        rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { isAllowed ->
            checks++
            link.store.change { it.copy(tellsCalls = isAllowed) }
        }
    Page(stringResource(R.string.with_computers), onBack, modifier) {
        Explanation(R.string.with_computers_text)
        Frame {
            SwitchRow(R.string.pause_calls, R.string.pause_calls_detail, choices.tellsCalls && hearsCalls, { isOn ->
                if (isOn && !hearsCalls) {
                    askCalls.launch(Calls.PERMISSION)
                } else {
                    link.store.change { it.copy(tellsCalls = isOn) }
                }
            })
            HorizontalDivider(color = LocalPalette.current.line)
            SwitchRow(R.string.can_ring, R.string.can_ring_detail, choices.canRing, { isOn ->
                link.store.change { it.copy(canRing = isOn) }
            })
            HorizontalDivider(color = LocalPalette.current.line)
            val isSharing = choices.sharesNotifications && readsNotifications
            SwitchRow(R.string.share_notifications, R.string.share_notifications_detail, isSharing, { isOn ->
                link.store.change { it.copy(sharesNotifications = isOn) }
                if (isOn && !readsNotifications) openNotificationAccess(context)
            })
            if (isSharing) {
                HorizontalDivider(color = LocalPalette.current.line)
                LinkRow(
                    stringResource(R.string.choose_apps),
                    R.drawable.ic_settings,
                    onApps,
                    detail = stringResource(R.string.choose_apps_detail),
                )
            }
        }
        if (choices.sharesNotifications && !readsNotifications) {
            Notice(stringResource(R.string.needs_notification_access), onClick = { openNotificationAccess(context) })
        }
    }
}

/** Only the settings of Android can give this permission. */
private fun openNotificationAccess(context: Context) {
    val list = Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS)
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
        context.startActivity(list)
        return
    }
    val component = notificationListener(context).flattenToString()
    val own =
        Intent(Settings.ACTION_NOTIFICATION_LISTENER_DETAIL_SETTINGS)
            .putExtra(Settings.EXTRA_NOTIFICATION_LISTENER_COMPONENT_NAME, component)
    try {
        context.startActivity(own)
    } catch (_: ActivityNotFoundException) {
        context.startActivity(list)
    }
}
