package io.github.jibrilfr.navette.ui

import io.github.jibrilfr.navette.core.Delivery
import io.github.jibrilfr.navette.core.Exchange
import io.github.jibrilfr.navette.core.Network
import io.github.jibrilfr.navette.core.Transfer

/** What the home screen shows. */
data class HomeView(
    val network: Network,
    val transfers: List<Transfer> = emptyList(),
    /** The last thing that was sent or received. */
    val last: Exchange? = null,
    /** How far the clipboard that was just sent went. */
    val clipboard: Delivery? = null,
    /** How far the files that were just sent went. */
    val files: Delivery? = null,
    /** This app has a more recent relay than the one of the network. */
    val isRelayOld: Boolean = false,
)
