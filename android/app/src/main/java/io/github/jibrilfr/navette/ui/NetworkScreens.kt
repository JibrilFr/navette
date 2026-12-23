package io.github.jibrilfr.navette.ui

import android.content.Context
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.Exchange
import io.github.jibrilfr.navette.core.Failure
import io.github.jibrilfr.navette.core.Network
import io.github.jibrilfr.navette.platform.Clipboard
import io.github.jibrilfr.navette.platform.ShareActivity

/** The home screen and the devices, that can send files. */
@Composable
internal fun NetworkScreens(
    session: Session,
    network: Network,
    last: Exchange?,
    rights: Rights,
    screen: String,
    onScreen: (String) -> Unit,
) {
    val context = LocalContext.current
    val resources = LocalResources.current
    val sending = rememberClipboardSending(session)
    val action = rememberAction()
    val messages = remember { SnackbarHostState() }
    var target by rememberSaveable { mutableStateOf<String?>(null) }
    val files =
        rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
            if (uris.isNotEmpty()) context.startActivity(ShareActivity.intent(context, uris, target))
        }
    val chooseFiles = { device: String? ->
        target = device
        files.launch(arrayOf("*/*"))
    }
    val others = network.devices.filterNot(Device::isThis)
    val openScreen by rememberUpdatedState(onScreen)
    LaunchedEffect(action.failure) {
        val failure = action.failure ?: return@LaunchedEffect
        // Without a recipient, the page of a device is where it can be changed.
        val change =
            resources.getString(R.string.change).takeIf { failure is Failure.NoRecipient && others.isNotEmpty() }
        val answer = messages.showSnackbar(resources.getString(failure.clipboardMessage()), change)
        if (answer == SnackbarResult.ActionPerformed) openScreen(Screens.DEVICE + others.first().id)
    }
    val device = others.find { Screens.DEVICE + it.id == screen }
    val own = network.devices.find(Device::isThis)
    Box(Modifier.fillMaxSize()) {
        if (device != null && own != null) {
            DeviceScreen(session, device, own, { onScreen(Screens.HOME) }, { chooseFiles(device.id) })
        } else {
            val actions =
                HomeActions(
                    onDevice = { onScreen(Screens.DEVICE + it.id) },
                    onAdd = { onScreen(Screens.INVITE) },
                    onRecent = { onScreen(Screens.HISTORY) },
                    onSettings = { onScreen(Screens.SETTINGS) },
                    onSendClipboard = {
                        action.run {
                            val copied = Clipboard.read(context)
                            if (copied == null) {
                                messages.showSnackbar(resources.getString(R.string.clipboard_empty))
                            } else {
                                sending
                                    .follow(session.ask { it.sendClipboard(copied.content, copied.isSensitive, false) })
                            }
                        }
                    },
                    onSendFile = { chooseFiles(others.singleOrNull()?.id) },
                    onRecover = { onScreen(Screens.RECOVER) },
                    onJoinAgain = {
                        action.run {
                            onScreen(Screens.JOIN)
                            leave(context, session)
                        }
                    },
                    onLeave = { action.run { leave(context, session) } },
                )
            HomeScreen(network, sending.delivery, last, actions, rights)
            HomeWindows(rights)
        }
        SnackbarHost(messages, Modifier.align(Alignment.BottomCenter).safeDrawingPadding())
    }
}

/** Forgets the network, its keys and what was exchanged. */
internal suspend fun leave(
    context: Context,
    session: Session,
) {
    session.ask { it.leave() }
    Clipboard.forgetImages(context)
}
