package io.github.jibrilfr.navette.ui

import androidx.activity.compose.BackHandler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberCoroutineScope
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.jibrilfr.navette.Creation
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.LinkState
import io.github.jibrilfr.navette.core.Network
import kotlinx.coroutines.launch

/** One screen, with what it says. */
internal class Place(
    val screen: String,
    val view: View,
    val passage: Passage,
)

/** What the screens use. It outlives them. */
internal class Kit(
    val session: Session,
    val rights: Rights,
    val courier: Courier,
    val navigation: Navigation,
    val firstTry: FirstTry,
    val usesSystemColors: Boolean,
    val onSystemColors: (Boolean) -> Unit,
)

@Composable
internal fun Screen(
    place: Place,
    kit: Kit,
) {
    val network = place.view.network
    val navigation = kit.navigation
    val onBack = { navigation.back(place.screen) }
    when (place.screen) {
        Screens.NONE -> {}

        Screens.BROKEN -> {
            BrokenScreen(kit.session)
        }

        Screens.WORDS -> {
            // The words are not shown again: only the button closes them.
            BackHandler {}
            (place.view.creation as? Creation.Words)?.let { WordsScreen(it, navigation::wordsKept) }
        }

        Screens.JOIN -> {
            val end = navigation::endPairing
            val other = network?.devices?.singleOrNull { !it.isThis }
            JoinScreen(kit.session, place.view.pairing, place.view.scanned, other, kit.rights, onBack, end)
        }

        Screens.RECOVER -> {
            RecoverScreen(kit.session, onBack, navigation::home)
        }

        else -> {
            if (network == null) FirstScreen(place, kit, onBack) else NetworkScreen(place, network, kit, onBack)
        }
    }
}

/** What is shown while this device has no network. */
@Composable
private fun FirstScreen(
    place: Place,
    kit: Kit,
    onBack: () -> Unit,
) {
    val open = kit.navigation.open
    when (place.screen) {
        Screens.CREATE -> {
            InstallScreen(kit.session, place.view.creation is Creation.Running, { open(Screens.GITHUB) }, onBack)
        }

        Screens.GITHUB -> {
            GitHubScreen(kit.session, place.view.creation is Creation.Running, onBack)
        }

        Screens.CREATE_LOCAL -> {
            CreateLocalScreen(kit.session, kit.rights, onBack)
        }

        Screens.WAY -> {
            WayScreen({ open(Screens.CREATE) }, { open(Screens.CREATE_LOCAL) }, onBack)
        }

        else -> {
            WelcomeScreen({ open(Screens.WAY) }, { open(Screens.JOIN) }, { open(Screens.RECOVER) }) {
                UpdateBanner(kit.session.updates)
            }
        }
    }
}

@Composable
private fun NetworkScreen(
    place: Place,
    network: Network,
    kit: Kit,
    onBack: () -> Unit,
) {
    val (session, open) = kit.session to kit.navigation.open
    when (place.screen) {
        // The network appears a little before its words.
        Screens.CREATE -> {
            InstallScreen(session, true, {}, onBack)
        }

        Screens.GITHUB -> {
            GitHubScreen(session, true, onBack)
        }

        Screens.RELAY -> {
            network.relay?.let { UpdateRelayScreen(session.relayCare, it, onBack) }
        }

        Screens.INVITE -> {
            InviteScreen(session, place.view.pairing, network, kit.navigation::endPairing)
        }

        Screens.HISTORY -> {
            HistoryScreen(session, place.view.shown.history, network.devices, onBack)
        }

        Screens.SETTINGS -> {
            val onPhone = { open(Screens.PHONE) }
            SettingsScreen(kit, network, onPhone, { open(Screens.RELAY) }, onBack)
        }

        Screens.PHONE -> {
            PhoneScreen(session.phone, kit.rights, { open(Screens.APPS) }, onBack)
        }

        Screens.APPS -> {
            AppsScreen(session.phone.store, onBack)
        }

        Screens.HOME -> {
            Home(place, network, kit)
        }

        else -> {
            OneDevice(place, network, kit, onBack)
        }
    }
}

@Composable
private fun Home(
    place: Place,
    network: Network,
    kit: Kit,
) {
    val scope = rememberCoroutineScope()
    val (courier, navigation) = kit.courier to kit.navigation
    val open = navigation.open
    val care = kit.session.relayCare
    val news by care.news.collectAsStateWithLifecycle()
    val relay = network.relay.takeIf { network.link == LinkState.Connected }
    LifecycleResumeEffect(relay) {
        relay?.let(care::look)
        onPauseOrDispose {}
    }
    val actions =
        HomeActions(
            onDevice = { open(Screens.DEVICE + it.id) },
            onAdd = { open(Screens.INVITE) },
            onRecent = { open(Screens.HISTORY) },
            onSettings = { open(Screens.SETTINGS) },
            onSendClipboard = courier::sendClipboard,
            onSendFile = { courier.chooseFiles(null) },
            onCancel = { scope.launch { kit.session.transfers.cancel(it.id) } },
            onRecover = { open(Screens.RECOVER) },
            onJoinAgain = navigation::joinAgain,
            onLeave = navigation::leave,
            onUpdateRelay = { open(Screens.RELAY) },
            onCloseRelay = care::close,
        )
    val last =
        place.view.shown.history
            .firstOrNull()
    val view =
        HomeView(
            network,
            place.view.transfers,
            last,
            courier.clipboard.delivery,
            courier.files.delivery,
            news.isAnnounced(network.relay),
        )
    val banner = @Composable { UpdateBanner(kit.session.updates) }
    HomeScreen(view, actions, kit.rights, courier.shuttle, place.passage, banner = banner) {
        FirstTryCard(kit.firstTry, last, courier::show)
    }
}

@Composable
private fun OneDevice(
    place: Place,
    network: Network,
    kit: Kit,
    onBack: () -> Unit,
) {
    val device = network.devices.find { Screens.DEVICE + it.id == place.screen } ?: return
    val own = network.devices.find(Device::isThis) ?: return
    DeviceScreen(kit.session, device, own, place.passage, onBack, { kit.courier.chooseFiles(device) })
}
