package io.github.jibrilfr.navette.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.SnackbarHost
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.platform.Followed
import io.github.jibrilfr.navette.platform.Right

/** The whole app: one screen at a time, and what stays over them. */
@Composable
fun NavetteRoot(
    session: Session,
    usesSystemColors: Boolean,
    onSystemColors: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    val shown by session.shown.collectAsStateWithLifecycle()
    val creation by session.creator.state.collectAsStateWithLifecycle()
    val scanned by session.scanned.collectAsStateWithLifecycle()
    val transfers by session.transfers.shown.collectAsStateWithLifecycle()
    val view = View(shown, creation, scanned, transfers.map(Followed::transfer))
    var asked by rememberSaveable { mutableStateOf(Screens.HOME) }
    val rights = rememberRights { if (it == Right.NEARBY) session.useLocalNetwork() } ?: return
    val courier = rememberCourier(session) { asked = Screens.DEVICE + it.id }
    LifecycleResumeEffect(session) {
        session.resume()
        onPauseOrDispose {}
    }
    val current = destination(asked, view)
    OnScanned(session, view, asked) { asked = Screens.JOIN }
    // A screen that cannot be shown anymore does not come back by itself later.
    LaunchedEffect(view.network == null) {
        if (view.network == null && current == Screens.WELCOME) asked = Screens.HOME
    }
    val navigation = remember(session, courier) { Navigation(session, courier) { asked = it } }
    val firstTry = rememberFirstTry(view, current)
    val kit = Kit(session, rights, courier, navigation, firstTry, usesSystemColors, onSystemColors)
    var seen by remember { mutableStateOf(current) }
    StatusBar(isUnderSky(seen))
    Box(modifier.fillMaxSize().background(LocalPalette.current.background)) {
        val previous = previous(current, view)?.let { destination(it, view) }?.takeIf { it != current }
        Stage(current, previous, { navigation.back(current, view) }, { seen = it }) { screen, passage ->
            Screen(Place(screen, rememberWhile(screen == current, view), passage), kit)
        }
        HomeWindows(rights, shown.state?.let { it.network != null }, seen == Screens.HOME)
        Told(courier, view.network?.devices.orEmpty())
    }
}

/** Over every screen: what the person must choose or know about what they send. */
@Composable
private fun BoxScope.Told(
    courier: Courier,
    devices: List<Device>,
) {
    val sharing =
        when {
            courier.unsent.isNotEmpty() -> Sharing.Failed(courier.unsent)
            courier.picked.isNotEmpty() -> Sharing.Choosing(courier.others())
            else -> null
        }
    if (sharing != null) ShareSheet(sharing.updated(devices), courier::send, courier::forget)
    SnackbarHost(courier.messages.host, Modifier.align(Alignment.BottomCenter).safeDrawingPadding())
}
