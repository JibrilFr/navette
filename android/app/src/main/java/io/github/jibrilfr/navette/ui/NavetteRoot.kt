package io.github.jibrilfr.navette.ui

import android.widget.Toast
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.jibrilfr.navette.Creation
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.core.Exchange
import io.github.jibrilfr.navette.core.Network
import io.github.jibrilfr.navette.core.Pairing
import io.github.jibrilfr.navette.core.State
import io.github.jibrilfr.navette.platform.Right

@Composable
fun NavetteRoot(
    session: Session,
    usesSystemColors: Boolean,
    onSystemColors: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    val shown by session.shown.collectAsStateWithLifecycle()
    val rights = rememberRights { if (it == Right.NEARBY) session.useLocalNetwork() } ?: return
    LifecycleResumeEffect(session) {
        session.resume()
        onPauseOrDispose {}
    }
    Box(modifier.fillMaxSize().background(LocalPalette.current.background)) {
        val state = shown.state
        if (shown.isBroken) {
            BrokenScreen(session)
        } else if (state != null) {
            CurrentScreen(session, state, shown.history, rights) { network, screen, onScreen ->
                when (screen) {
                    Screens.PHONE -> {
                        PhoneScreen(session.phone, { onScreen(Screens.APPS) }, { onScreen(Screens.SETTINGS) })
                    }

                    Screens.APPS -> {
                        AppsScreen(session.phone.store, { onScreen(Screens.PHONE) })
                    }

                    else -> {
                        val onPhone = { onScreen(Screens.PHONE) }
                        val onBack = { onScreen(Screens.HOME) }
                        SettingsScreen(session, network, rights, usesSystemColors, onSystemColors, onPhone, onBack)
                    }
                }
            }
        }
    }
}

@Composable
private fun CurrentScreen(
    session: Session,
    state: State,
    history: List<Exchange>,
    rights: Rights,
    settings: @Composable (network: Network, screen: String, onScreen: (String) -> Unit) -> Unit,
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
        session.scanned.value = null
        screen = parent(screen)
    }
    val network = state.network
    val pairing = state.pairing
    val scanned by session.scanned.collectAsStateWithLifecycle()
    val isBusy = isBusy(pairing, creation, screen)
    OnScanned(session, scanned, network != null, isBusy) { screen = Screens.JOIN }
    val endPairing = {
        session.scanned.value = null
        session.closePairing()
        home()
    }
    LaunchedEffect(network == null) { if (network == null && screen in SETTINGS_SCREENS) home() }
    when {
        screen == Screens.RECOVER -> {
            RecoverScreen(session, home, home)
        }

        screen == Screens.JOIN && (network == null || pairing != Pairing.None) -> {
            JoinScreen(session, pairing, scanned, rights, endPairing, endPairing)
        }

        // The network appears a little before its words.
        network == null || creation == Creation.Running -> {
            FirstScreens(session, screen, creation == Creation.Running, rights, { screen = it })
        }

        else -> {
            when (screen) {
                in SETTINGS_SCREENS -> settings(network, screen) { screen = it }
                Screens.INVITE -> InviteScreen(session, pairing, network.relay, endPairing)
                Screens.HISTORY -> HistoryScreen(session, history, home)
                else -> NetworkScreens(session, network, history.firstOrNull(), rights, screen, { screen = it })
            }
        }
    }
}

/** Whether the person is doing something that must not be interrupted. */
private fun isBusy(
    pairing: Pairing,
    creation: Creation,
    screen: String,
) = pairing != Pairing.None || creation != Creation.None || screen !in listOf(Screens.HOME, Screens.JOIN)

/** Another app scanned a code: it is only useful to a device without a network. */
@Composable
private fun OnScanned(
    session: Session,
    scanned: String?,
    hasNetwork: Boolean,
    isBusy: Boolean,
    onJoin: () -> Unit,
) {
    val join by rememberUpdatedState(onJoin)
    val context = LocalContext.current
    LaunchedEffect(scanned) {
        if (scanned != null && hasNetwork) {
            session.scanned.value = null
            Toast.makeText(context, R.string.already_linked, Toast.LENGTH_LONG).show()
        } else if (scanned != null && isBusy) {
            // A link must not interrupt what the person does: it can be scanned again.
            session.scanned.value = null
        } else if (scanned != null) {
            join()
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
    rights: Rights,
    onScreen: (String) -> Unit,
) {
    val chooseWay = { onScreen(Screens.WAY) }
    when {
        screen == Screens.CREATE || isCreating -> {
            CreateScreen(session, isCreating, chooseWay)
        }

        screen == Screens.CREATE_LOCAL -> {
            CreateLocalScreen(session, rights, chooseWay)
        }

        screen == Screens.WAY -> {
            WayScreen({ onScreen(Screens.CREATE) }, { onScreen(Screens.CREATE_LOCAL) }, { onScreen(Screens.HOME) })
        }

        else -> {
            WelcomeScreen(chooseWay, { onScreen(Screens.JOIN) }, { onScreen(Screens.RECOVER) })
        }
    }
}
