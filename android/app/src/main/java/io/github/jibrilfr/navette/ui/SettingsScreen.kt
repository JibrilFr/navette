package io.github.jibrilfr.navette.ui

import android.content.Intent
import android.os.Build
import android.provider.Settings
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.LifecycleResumeEffect
import io.github.jibrilfr.navette.BuildConfig
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.core.Network
import io.github.jibrilfr.navette.platform.Clipboard
import io.github.jibrilfr.navette.platform.Notifications

@Composable
fun SettingsScreen(
    session: Session,
    network: Network,
    usesSystemColors: Boolean,
    onSystemColors: (Boolean) -> Unit,
    onPhone: () -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val action = rememberAction()
    var isLeaving by remember { mutableStateOf(false) }
    Page(stringResource(R.string.settings), onBack, modifier) {
        BackgroundNotice()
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
                {
                    val intent =
                        Intent(Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS)
                            .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
                            .putExtra(Settings.EXTRA_CHANNEL_ID, Notifications.CONNECTION)
                    context.startActivity(intent)
                },
                detail = stringResource(R.string.hide_notification_detail),
            )
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                SwitchRow(
                    R.string.system_colors,
                    R.string.system_colors_detail,
                    usesSystemColors,
                    onChange = onSystemColors,
                )
            }
        }
        network.relay?.let {
            Text(stringResource(R.string.create_title), style = MaterialTheme.typography.titleSmall)
            Text(it, color = LocalPalette.current.soft, style = MaterialTheme.typography.bodyMedium)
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
                action.run {
                    session.ask { it.leave() }
                    Clipboard.forgetImages(context)
                }
            },
        )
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
