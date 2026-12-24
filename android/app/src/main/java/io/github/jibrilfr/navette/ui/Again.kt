package io.github.jibrilfr.navette.ui

import io.github.jibrilfr.navette.core.Delivery
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.Exchange
import io.github.jibrilfr.navette.core.ExchangeKind

/** How something that did not arrive can be sent again. */
internal enum class Again {
    NO,
    RESEND,

    /** The file is not on this device anymore: the person must choose it again. */
    CHOOSE,
}

/** For a device that left the network, nothing can be done. */
internal fun again(
    exchange: Exchange,
    devices: List<Device>,
): Again {
    val missed = exchange.delivery as? Delivery.Missed ?: return Again.NO
    val isThere = devices.any { !it.isThis && it.name in missed.devices }
    return when {
        missed.canResend -> Again.RESEND
        exchange.kind is ExchangeKind.File && isThere -> Again.CHOOSE
        else -> Again.NO
    }
}
