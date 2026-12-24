package io.github.jibrilfr.navette.ui

import io.github.jibrilfr.navette.Creation
import io.github.jibrilfr.navette.Shown
import io.github.jibrilfr.navette.core.Pairing
import io.github.jibrilfr.navette.core.Transfer

/** The screens. */
internal object Screens {
    /** Nothing was read yet. */
    const val NONE = "none"
    const val BROKEN = "broken"
    const val WELCOME = "welcome"
    const val WORDS = "words"
    const val HOME = "home"
    const val WAY = "way"
    const val CREATE = "create"
    const val CREATE_LOCAL = "create-local"
    const val JOIN = "join"
    const val JOIN_CODE = "join-code"
    const val RECOVER = "recover"

    /** The name of this device, then the first device to add: they end the creation of a network. */
    const val FIRST_NAME = "first-name"
    const val FIRST_INVITE = "first-invite"

    /** The name of this device, once it is in a network that exists. */
    const val NAME = "name"
    const val INVITE = "invite"
    const val HISTORY = "history"
    const val SETTINGS = "settings"
    const val RELAY = "relay"
    const val PHONE = "phone"
    const val APPS = "apps"
    const val DEVICE = "device/"
}

/** What decides which screen can be shown, and what it says. */
internal data class View(
    val shown: Shown,
    val creation: Creation = Creation.None,
    /** A code that another app scanned. */
    val scanned: String? = null,
    val transfers: List<Transfer> = emptyList(),
) {
    val network get() = shown.state?.network
    val pairing get() = shown.state?.pairing ?: Pairing.None
}

private val FIRST_SCREENS = listOf(Screens.WAY, Screens.CREATE, Screens.CREATE_LOCAL)
internal val JOIN_SCREENS = listOf(Screens.JOIN, Screens.JOIN_CODE)
private val NETWORK_SCREENS =
    listOf(
        Screens.FIRST_NAME,
        Screens.FIRST_INVITE,
        Screens.NAME,
        Screens.INVITE,
        Screens.HISTORY,
        Screens.SETTINGS,
        Screens.RELAY,
        Screens.PHONE,
        Screens.APPS,
    )

/** The screens that add a device to a network, this one or another. */
internal fun isPairing(screen: String) =
    screen in JOIN_SCREENS || screen == Screens.INVITE || screen == Screens.FIRST_INVITE

/** The first launch: what follows a screen, once the person did what it asks. */
internal fun next(screen: String): String =
    when (screen) {
        Screens.WORDS, Screens.CREATE_LOCAL -> Screens.FIRST_NAME
        Screens.FIRST_NAME -> Screens.FIRST_INVITE
        Screens.JOIN, Screens.JOIN_CODE, Screens.RECOVER -> Screens.NAME
        else -> Screens.HOME
    }

/** The screen that is really shown when the person asked for [asked]. */
internal fun destination(
    asked: String,
    view: View,
): String =
    when {
        view.shown.isBroken -> Screens.BROKEN

        view.shown.state == null -> Screens.NONE

        view.creation is Creation.Words -> Screens.WORDS

        // The network appears a little before its words.
        view.creation is Creation.Running -> Screens.CREATE

        asked == Screens.RECOVER -> asked

        asked in JOIN_SCREENS && (view.network == null || view.pairing != Pairing.None) -> asked

        view.network == null -> asked.takeIf { it in FIRST_SCREENS } ?: Screens.WELCOME

        asked == Screens.CREATE_LOCAL -> next(asked)

        asked in NETWORK_SCREENS || isDevice(asked, view) -> asked

        else -> Screens.HOME
    }

private fun isDevice(
    asked: String,
    view: View,
) = view.network
    ?.devices
    .orEmpty()
    .any { Screens.DEVICE + it.id == asked }

/** Where the way back leads from what is shown. A pairing is given up as a whole. */
internal fun previous(
    screen: String,
    view: View,
): String? = if (screen == Screens.JOIN_CODE && view.pairing != Pairing.None) Screens.HOME else parent(screen)

/** Where the way back leads. It is null where Android decides, or where there is no way back. */
internal fun parent(screen: String): String? =
    when (screen) {
        Screens.NONE, Screens.BROKEN, Screens.WELCOME, Screens.WORDS, Screens.HOME -> null
        Screens.PHONE -> Screens.SETTINGS
        Screens.APPS -> Screens.PHONE
        Screens.CREATE, Screens.CREATE_LOCAL -> Screens.WAY
        Screens.JOIN_CODE -> Screens.JOIN
        else -> Screens.HOME
    }

/** From the first screen to the last one. The page of a device is next to the settings. */
private val LEVELS =
    listOf(
        listOf(Screens.NONE, Screens.BROKEN, Screens.WELCOME),
        listOf(Screens.WAY, Screens.JOIN, Screens.RECOVER),
        listOf(Screens.CREATE, Screens.CREATE_LOCAL, Screens.JOIN_CODE),
        listOf(Screens.WORDS),
        listOf(Screens.FIRST_NAME, Screens.NAME),
        listOf(Screens.FIRST_INVITE),
        listOf(Screens.HOME),
        listOf(Screens.INVITE, Screens.HISTORY, Screens.SETTINGS, Screens.RELAY),
        listOf(Screens.PHONE),
        listOf(Screens.APPS),
    )

/** How far a screen is from the first one: the screens move forward when it grows. */
internal fun depth(screen: String): Int {
    val known = if (screen.startsWith(Screens.DEVICE)) Screens.SETTINGS else screen
    return LEVELS.indexOfFirst { known in it }
}

/** Whether the top of the screen is the sky, which is dark in both themes. */
internal fun isUnderSky(screen: String) = screen == Screens.HOME || screen == Screens.WELCOME
