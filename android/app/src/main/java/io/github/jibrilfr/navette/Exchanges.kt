package io.github.jibrilfr.navette

import android.content.Context
import io.github.jibrilfr.navette.platform.PastedImages
import io.github.jibrilfr.navette.platform.ProblemNotifications

/** Sends something again. A notification may say that it did not arrive: it is over. */
suspend fun Session.resend(
    context: Context,
    exchange: String,
): String {
    ProblemNotifications.forgetNotDelivered(context, exchange)
    return ask { it.resend(exchange) }
}

/** Forgets an exchange, and the notification that says that it did not arrive. */
suspend fun Session.forget(
    context: Context,
    exchange: String,
) {
    ask { it.forgetExchanges(exchange) }
    ProblemNotifications.forgetNotDelivered(context, exchange)
}

suspend fun Session.forgetAll(context: Context) {
    ask { it.forgetExchanges(null) }
    ProblemNotifications.forgetNotDelivered(context)
    PastedImages.forget(context)
}
