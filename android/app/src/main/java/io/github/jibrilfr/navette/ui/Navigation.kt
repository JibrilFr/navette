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
    fun back(
        screen: String,
        view: View,
    ) {
        val previous = previous(screen, view) ?: Screens.HOME
        if (isPairing(screen)) endPairing()
        if (screen == Screens.RELAY) session.relayCare.finish()
        open(previous)
    }

    /** The person did what [screen] asks. */
    fun goOn(screen: String) {
        if (isPairing(screen)) endPairing()
        open(next(screen))
    }

    /** The person has seen the result, or gives up. */
    fun endPairing() {
        session.scanned.value = null
        session.closePairing()
        home()
    }

    fun wordsKept() {
        session.creator.wordsKept()
        goOn(Screens.WORDS)
    }

    fun joinAgain() {
        // The network is only forgotten a little later: the home screen is not left before.
        open(Screens.JOIN)
        leave()
    }

    fun leave() = courier.leaving.run { session.leave() }
}
