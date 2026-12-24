package io.github.jibrilfr.navette.ui

import androidx.annotation.PluralsRes
import androidx.annotation.StringRes

/** A sentence, with the devices that it names. */
sealed interface Sentence {
    data class Plain(
        @StringRes val text: Int,
    ) : Sentence

    data class Named(
        @StringRes val text: Int,
        val devices: List<String>,
    ) : Sentence

    /** Its verb changes with the number of devices. */
    data class Counted(
        @PluralsRes val text: Int,
        val devices: List<String>,
    ) : Sentence
}
