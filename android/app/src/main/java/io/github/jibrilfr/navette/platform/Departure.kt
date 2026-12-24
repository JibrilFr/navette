package io.github.jibrilfr.navette.platform

import androidx.annotation.StringRes
import java.io.Serializable

/** What became of files to send. */
data class Departure(
    /** The exchanges of those that left. */
    val exchanges: List<String> = emptyList(),
    val unsent: List<Unsent> = emptyList(),
) {
    operator fun plus(other: Departure) = Departure(exchanges + other.exchanges, unsent + other.unsent)
}

/** A file that did not leave, for which devices, and why. */
data class Unsent(
    val name: String,
    val devices: List<String>,
    @StringRes val reason: Int,
) : Serializable {
    private companion object {
        const val serialVersionUID = 1L
    }
}
