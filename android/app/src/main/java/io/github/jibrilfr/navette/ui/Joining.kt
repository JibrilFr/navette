package io.github.jibrilfr.navette.ui

import io.github.jibrilfr.navette.core.Pairing

/** What the screen to join a network shows. */
internal enum class Joining {
    /** The code was read. */
    STEPS,

    /** Another app scanned a code: only the person starts it, because any app can open such a link. */
    CONFIRMING,
    SCANNING,
    TYPING,
}

internal fun joining(
    view: View,
    isByCode: Boolean,
    hasCamera: Boolean,
): Joining =
    when {
        view.pairing != Pairing.None -> Joining.STEPS
        view.scanned != null -> Joining.CONFIRMING
        isByCode || !hasCamera -> Joining.TYPING
        else -> Joining.SCANNING
    }
