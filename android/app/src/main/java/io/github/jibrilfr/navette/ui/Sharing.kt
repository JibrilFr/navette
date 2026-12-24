package io.github.jibrilfr.navette.ui

import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.platform.Unsent

/** Where the person is, when they share something. */
sealed interface Sharing {
    /** They choose a device. [text] is the start of what will be sent, if it is a text. */
    data class Choosing(
        val devices: List<Device>,
        val text: String? = null,
    ) : Sharing

    data object Sending : Sharing

    /** Some files did not leave. */
    data class Failed(
        val files: List<Unsent>,
    ) : Sharing
}

/** The devices come and go while the person chooses: what is said of them must stay true. */
internal fun Sharing.updated(now: List<Device>): Sharing =
    if (this is Sharing.Choosing) {
        copy(devices = devices.mapNotNull { device -> now.find { it.id == device.id } })
    } else {
        this
    }

/**
 * The devices that the person already chose in the share menu, which only names a [shortcut]. [all] is the one of every
 * device.
 */
internal fun chosen(
    devices: List<Device>,
    shortcut: String?,
    all: String,
): List<Device> = if (shortcut == all) devices else devices.filter { it.id == shortcut }

/** The start of a text, on one line: empty lines could hide what follows. */
internal fun startOf(text: String): String = text.trimStart().take(SHOWN).replace(BLANKS, " ")

/** More than what is shown on the largest screen. */
private const val SHOWN = 500
private val BLANKS = Regex("\\s+")
