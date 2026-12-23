package io.github.jibrilfr.navette.ui

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.StringRes
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.core.content.ContextCompat
import androidx.core.content.edit
import androidx.lifecycle.compose.LifecycleResumeEffect
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.platform.LocalNetwork
import io.github.jibrilfr.navette.platform.Notifications

/**
 * Explains the permanent notification, asks to show notifications and to find the devices around, then offers once to
 * hide that notification alone. Everything else works without.
 */
@Composable
fun AskPermissions(session: Session) {
    val context = LocalContext.current
    val kept = remember { context.getSharedPreferences("notifications", Context.MODE_PRIVATE) }
    var isExplained by rememberSaveable { mutableStateOf(!mustAskNotifications(context)) }
    var isOffered by remember { mutableStateOf(kept.getBoolean(OFFERED, false)) }
    var isShown by remember { mutableStateOf(Notifications.isConnectionShown(context)) }
    LifecycleResumeEffect(Unit) {
        isShown = Notifications.isConnectionShown(context)
        onPauseOrDispose {}
    }
    if (!isExplained) {
        Choice(R.string.notice_title, R.string.notice_text, R.string.notice_allow, null) { isExplained = true }
        return
    }
    val notifications =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) Manifest.permission.POST_NOTIFICATIONS else null
    Ask(session, listOfNotNull(notifications, LocalNetwork.permission)) {
        isShown = Notifications.isConnectionShown(context)
    }
    if (isShown && !isOffered) {
        Choice(R.string.hide_title, R.string.hide_text, R.string.hide_open, R.string.hide_keep) { isAccepted ->
            isOffered = true
            kept.edit { putBoolean(OFFERED, true) }
            if (isAccepted) Notifications.openConnectionSettings(context)
        }
    }
}

private const val OFFERED = "hiding-offered"

/** Only once: after a refusal, Android would not show its question again. */
private fun mustAskNotifications(context: Context): Boolean {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return false
    val permission = Manifest.permission.POST_NOTIFICATIONS
    val isAllowed = ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED
    return !isAllowed && (context as? Activity)?.shouldShowRequestPermissionRationale(permission) != true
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

/** Asks to find the devices around. */
@Composable
fun AskLocalNetwork(session: Session) = Ask(session, listOfNotNull(LocalNetwork.permission))

@Composable
private fun Ask(
    session: Session,
    permissions: List<String>,
    onAnswer: () -> Unit = {},
) {
    val context = LocalContext.current
    var isAsked by rememberSaveable { mutableStateOf(false) }
    val request =
        rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
            if (LocalNetwork.isAllowed(context)) session.useLocalNetwork()
            onAnswer()
        }
    LaunchedEffect(Unit) {
        if (!isAsked && permissions.isNotEmpty()) {
            isAsked = true
            request.launch(permissions.toTypedArray())
        }
    }
}
