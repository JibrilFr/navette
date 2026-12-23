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
    ) : Sharing
}

/** The devices come and go while the person chooses: what is said of them must stay true. */
internal fun Sharing.updated(now: List<Device>): Sharing =
    if (this is Sharing.Choosing) {
        Sharing.Choosing(devices.mapNotNull { device -> now.find { it.id == device.id } })
    } else {
        this
    }
