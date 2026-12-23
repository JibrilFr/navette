package io.github.jibrilfr.navette.ui

import android.Manifest
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.platform.LocalNetwork

/** Asks to show received files and to find the devices around. Everything else works without. */
@Composable
fun AskPermissions(session: Session) {
    val notifications =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) Manifest.permission.POST_NOTIFICATIONS else null
    Ask(session, listOfNotNull(notifications, LocalNetwork.permission))
}

/** Asks to find the devices around. */
@Composable
fun AskLocalNetwork(session: Session) = Ask(session, listOfNotNull(LocalNetwork.permission))

@Composable
private fun Ask(
    session: Session,
    permissions: List<String>,
) {
    val context = LocalContext.current
    var isAsked by rememberSaveable { mutableStateOf(false) }
    val request =
        rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
            if (LocalNetwork.isAllowed(context)) session.useLocalNetwork()
        }
    LaunchedEffect(Unit) {
        if (!isAsked && permissions.isNotEmpty()) {
            isAsked = true
            request.launch(permissions.toTypedArray())
        }
    }
}
