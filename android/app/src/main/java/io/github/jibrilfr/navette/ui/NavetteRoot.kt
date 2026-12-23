package io.github.jibrilfr.navette.ui

import android.Manifest
import android.net.Uri
import android.os.Build
import android.widget.Toast
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.jibrilfr.navette.Creation
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.Exchange
import io.github.jibrilfr.navette.core.Network
import io.github.jibrilfr.navette.core.Pairing
import io.github.jibrilfr.navette.core.Problem
import io.github.jibrilfr.navette.core.State
import io.github.jibrilfr.navette.platform.Clipboard
import io.github.jibrilfr.navette.platform.ShareActivity

/** The screens. The home screen, or the welcome screen, is always under the others. */
private object Screens {
    const val HOME = "home"
    const val CREATE = "create"
    const val JOIN = "join"
    const val RECOVER = "recover"
    const val INVITE = "invite"
    const val HISTORY = "history"
    const val SETTINGS = "settings"
    const val DEVICE = "device/"
}

@Composable
fun NavetteRoot(
    session: Session,
    usesSystemColors: Boolean,
    onSystemColors: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    val shown by session.shown.collectAsStateWithLifecycle()
    LifecycleResumeEffect(session) {
        session.resume()
        onPauseOrDispose {}
    }
    Box(modifier.fillMaxSize().background(LocalPalette.current.background)) {
        val state = shown.state
        if (shown.isBroken) {
            BrokenScreen(session)
        } else if (state != null) {
            CurrentScreen(session, state, shown.history) { onBack, network ->
                SettingsScreen(session, network, usesSystemColors, onSystemColors, onBack)
            }
        }
    }
}

@Composable
private fun CurrentScreen(
    session: Session,
    state: State,
    history: List<Exchange>,
    settings: @Composable (onBack: () -> Unit, network: Network) -> Unit,
) {
    var screen by rememberSaveable { mutableStateOf(Screens.HOME) }
    val creation by session.creator.state.collectAsStateWithLifecycle()
    val toKeep = creation as? Creation.Words
    if (toKeep != null) {
        // The words are not shown again: only the button closes them.
        BackHandler {}
        WordsScreen(toKeep.relay, toKeep.words, {
            session.creator.wordsKept()
            screen = Screens.INVITE
        })
        return
    }
    val home = { screen = Screens.HOME }
    BackHandler(screen != Screens.HOME) {
        if (screen == Screens.INVITE || screen == Screens.JOIN) session.closePairing()
        home()
    }
    val network = state.network
    val pairing = state.pairing
    val endPairing = {
        session.closePairing()
        home()
    }
    LaunchedEffect(network == null) { if (network == null && screen == Screens.SETTINGS) home() }
    when {
        screen == Screens.RECOVER -> {
            RecoverScreen(session, home, home)
        }

        screen == Screens.JOIN && (network == null || pairing != Pairing.None) -> {
            JoinScreen(session, pairing, endPairing, endPairing)
        }

        // The network appears a little before its words.
        network == null || creation == Creation.Running -> {
            FirstScreens(session, screen, creation == Creation.Running, { screen = it })
        }

        else -> {
            when (screen) {
                Screens.SETTINGS -> settings(home, network)
                Screens.INVITE -> InviteScreen(session, pairing, endPairing)
                Screens.HISTORY -> HistoryScreen(session, history, home)
                else -> NetworkScreens(session, network, screen, { screen = it })
            }
        }
    }
}

/** The storage cannot be read. It is tried again each time the app is opened. */
@Composable
private fun BrokenScreen(session: Session) {
    val action = rememberAction()
    var isAsking by remember { mutableStateOf(false) }
    Page(stringResource(R.string.app_name), null) {
        Notice(stringResource(R.string.storage_broken))
        FailureNotice(action.failure)
        MainButton(
            stringResource(R.string.start_again),
            { isAsking = true },
            isMain = false,
            isBusy = action.isRunning,
        )
    }
    if (isAsking) {
        Confirmation(
            stringResource(R.string.start_again_title),
            stringResource(R.string.start_again_text),
            stringResource(R.string.start_again),
            { isAsking = false },
            { action.run { session.startAgain() } },
        )
    }
}

/** What is shown while this device has no network. */
@Composable
private fun FirstScreens(
    session: Session,
    screen: String,
    isCreating: Boolean,
    onScreen: (String) -> Unit,
) {
    if (screen == Screens.CREATE || isCreating) {
        CreateScreen(session, isCreating, { onScreen(Screens.HOME) })
    } else {
        WelcomeScreen(
            { onScreen(Screens.CREATE) },
            { onScreen(Screens.JOIN) },
            { onScreen(Screens.RECOVER) },
        )
    }
}

/** The home screen and the devices, that can send files. */
@Composable
private fun NetworkScreens(
    session: Session,
    network: Network,
    screen: String,
    onScreen: (String) -> Unit,
) {
    val context = LocalContext.current
    val action = rememberAction()
    val messages = remember { SnackbarHostState() }
    var target by rememberSaveable { mutableStateOf<String?>(null) }
    val files =
        rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris: List<Uri> ->
            if (uris.isNotEmpty()) context.startActivity(ShareActivity.intent(context, uris, target))
        }
    AskNotifications()
    val empty = stringResource(R.string.clipboard_empty)
    val failure = action.failure?.let { stringResource(it.message()) }
    LaunchedEffect(action.failure) { failure?.let { messages.showSnackbar(it) } }
    val device = network.devices.find { Screens.DEVICE + it.id == screen }
    val own = network.devices.find(Device::isThis)
    Box(Modifier.fillMaxSize()) {
        if (device != null && own != null) {
            DeviceScreen(session, device, own, { onScreen(Screens.HOME) }, {
                target = device.id
                files.launch(arrayOf("*/*"))
            })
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
                                messages.showSnackbar(empty)
                            } else {
                                session.ask { it.sendClipboard(copied.content, copied.isSensitive, false) }
                                Toast.makeText(context, R.string.sent, Toast.LENGTH_SHORT).show()
                            }
                        }
                    },
                    onSendFile = {
                        target = null
                        files.launch(arrayOf("*/*"))
                    },
                    onProblem = { if (it == Problem.CONFLICT) onScreen(Screens.RECOVER) },
                )
            HomeScreen(network, action.isRunning, actions)
        }
        SnackbarHost(messages, Modifier.align(Alignment.BottomCenter).safeDrawingPadding())
    }
}

/** Asked once there is a network: received files are announced by a notification. */
@Composable
private fun AskNotifications() {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
    var isAsked by rememberSaveable { mutableStateOf(false) }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {}
    LaunchedEffect(Unit) {
        if (!isAsked) {
            isAsked = true
            permission.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }
}
