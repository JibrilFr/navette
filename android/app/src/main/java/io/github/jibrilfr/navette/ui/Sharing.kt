package io.github.jibrilfr.navette.ui

import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.platform.Unsent

/** Where the person is, when they share something. */
sealed interface Sharing {
    /** They choose a device. */
    data class Choosing(
        val devices: List<Device>,
    ) : Sharing

    data object Sending : Sharing

    /** Some files did not leave. */
    data class Failed(
        val files: List<Unsent>,
        val devices: List<String>,
    ) : Sharing
}
