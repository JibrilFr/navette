package io.github.jibrilfr.navette.ui

import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.closePairing

/** Goes from a screen to another. */
internal class Navigation(
    private val session: Session,
    private val courier: Courier,
    val open: (screen: String) -> Unit,
) {
    fun home() = open(Screens.HOME)

    /** The arrow and the gesture do the same thing. */
    fun back(screen: String) {
        if (screen == Screens.INVITE || screen == Screens.JOIN) endPairing()
        if (screen == Screens.RELAY) session.relayCare.finish()
        open(parent(screen) ?: Screens.HOME)
    }

    /** The person has seen the result, or gives up. */
    fun endPairing() {
        session.scanned.value = null
        session.closePairing()
        home()
    }

    fun wordsKept() {
        session.creator.wordsKept()
        open(Screens.INVITE)
    }

    fun joinAgain() {
        // The network is only forgotten a little later: the home screen is not left before.
        open(Screens.JOIN)
        leave()
    }

    fun leave() = courier.leaving.run { session.leave() }
}
