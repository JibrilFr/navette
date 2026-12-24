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
    const val GITHUB = "create-github"
    const val CREATE_LOCAL = "create-local"
    const val JOIN = "join"
    const val RECOVER = "recover"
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

private val FIRST_SCREENS = listOf(Screens.WAY, Screens.CREATE, Screens.GITHUB, Screens.CREATE_LOCAL)
private val NETWORK_SCREENS =
    listOf(Screens.INVITE, Screens.HISTORY, Screens.SETTINGS, Screens.RELAY, Screens.PHONE, Screens.APPS)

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
        view.creation is Creation.Running -> if (view.creation.isWithKey) Screens.CREATE else Screens.GITHUB

        asked == Screens.RECOVER -> asked

        asked == Screens.JOIN && (view.network == null || view.pairing != Pairing.None) -> asked

        view.network == null -> asked.takeIf { it in FIRST_SCREENS } ?: Screens.WELCOME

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

/** Where the way back leads. It is null where Android decides, or where there is no way back. */
internal fun parent(screen: String): String? =
    when (screen) {
        Screens.NONE, Screens.BROKEN, Screens.WELCOME, Screens.WORDS, Screens.HOME -> null
        Screens.PHONE -> Screens.SETTINGS
        Screens.APPS -> Screens.PHONE
        Screens.CREATE, Screens.CREATE_LOCAL -> Screens.WAY
        Screens.GITHUB -> Screens.CREATE
        else -> Screens.HOME
    }

/** From the first screen to the last one. The page of a device is next to the settings. */
private val LEVELS =
    listOf(
        listOf(Screens.NONE, Screens.BROKEN, Screens.WELCOME),
        listOf(Screens.WAY, Screens.JOIN, Screens.RECOVER),
        listOf(Screens.CREATE, Screens.CREATE_LOCAL),
        listOf(Screens.GITHUB),
        listOf(Screens.WORDS),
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
