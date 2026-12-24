package io.github.jibrilfr.navette.platform

import android.content.Context
import android.content.res.Resources
import androidx.annotation.StringRes
import androidx.core.app.NotificationCompat
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.Delivery
import io.github.jibrilfr.navette.core.Exchange
import io.github.jibrilfr.navette.core.ExchangeKind
import io.github.jibrilfr.navette.core.IncomingFile
import io.github.jibrilfr.navette.ui.Sentence
import io.github.jibrilfr.navette.ui.names
import io.github.jibrilfr.navette.ui.read
import io.github.jibrilfr.navette.ui.sentence
import java.util.UUID

/** Tells what went wrong while nobody was looking: what it is, for which device, and what can be done. */
object ProblemNotifications {
    private const val NOT_DELIVERED_ID = 2
    private const val COPY_FAILED_ID = 3
    private const val NOT_SENT_ID = 5
    private const val NOT_SAVED_ID = 6

    /**
     * Something that was sent will not arrive. Without an [exchange], it is always the answer of the person to a
     * notification, which is not in the exchanges.
     */
    fun notDelivered(
        context: Context,
        exchange: Exchange?,
    ) {
        val resources = context.resources
        val notification = problem(context, resources.read(lostTitle(exchange)))
        if (exchange != null) {
            val what = resources.nameOf(exchange.kind)
            val delivery = exchange.delivery
            if (delivery is Delivery.Missed && delivery.canResend) {
                notification.setContentText(what).addAction(NotificationActions.resend(context, exchange.id))
            } else if (delivery is Delivery.Missed && exchange.kind is ExchangeKind.File) {
                setLongText(notification, what + "\n" + context.getString(R.string.choose_again))
            } else {
                notification.setContentText(what)
            }
        }
        // The recent exchanges have all of them.
        Notifications.showLatest(context, NOT_DELIVERED_ID, notification, tag = exchange?.id.orEmpty())
    }

    fun forgetNotDelivered(
        context: Context,
        exchange: String,
    ) = Notifications.hide(context, NOT_DELIVERED_ID, exchange)

    /** All of them. */
    fun forgetNotDelivered(context: Context) =
        Notifications.shown(context, NOT_DELIVERED_ID).forEach { Notifications.hide(context, it.id, it.tag) }

    /** These files did not even leave. */
    fun notSent(
        context: Context,
        unsent: List<Unsent>,
    ) = together(unsent).forEach { (names, devices, reason) ->
        val resources = context.resources
        val to = resources.names(devices)
        val title =
            names.singleOrNull()?.let { resources.getString(R.string.file_not_sent, it, to) }
                ?: resources.getQuantityString(R.plurals.files_not_sent, names.size, names.size, to)
        val notification = problem(context, title)
        val others = names.takeIf { it.size > 1 }?.joinToString(prefix = "\n").orEmpty()
        setLongText(notification, context.getString(reason) + others)
        // Several files can have the same name.
        Notifications.show(context, NOT_SENT_ID, notification, tag = UUID.randomUUID().toString())
    }

    fun fileNotSaved(
        context: Context,
        file: IncomingFile,
    ) {
        val notification = problem(context, context.getString(R.string.file_not_saved)).setContentText(file.name)
        // The core still has all of them, and gives them again at the next start.
        Notifications.showLatest(context, NOT_SAVED_ID, notification, tag = file.id)
    }

    fun copyFailed(context: Context) =
        Notifications.show(context, COPY_FAILED_ID, problem(context, context.getString(R.string.copy_failed)))

    private fun setLongText(
        notification: NotificationCompat.Builder,
        text: String,
    ) = notification.setContentText(text).setStyle(NotificationCompat.BigTextStyle().bigText(text))

    private fun problem(
        context: Context,
        title: String,
    ) = Notifications
        .builder(context, Notifications.PROBLEMS)
        .setContentTitle(title)
        .setContentIntent(Notifications.open(context))
        .setAutoCancel(true)
}

/** Files that stayed for the same reason: the person must know all of them, and Android does not show many. */
internal data class UnsentTogether(
    val names: List<String>,
    val devices: List<String>,
    @StringRes val reason: Int,
)

internal fun together(unsent: List<Unsent>): List<UnsentTogether> =
    unsent
        .groupBy({ it.devices to it.reason }, Unsent::name)
        .map { (same, names) -> UnsentTogether(names, same.first, same.second) }

/**
 * What did not arrive, and for whom. Only an answer to a notification has no exchange. If some devices may still get
 * it, the title does not name the others.
 */
internal fun lostTitle(exchange: Exchange?): Sentence {
    if (exchange == null) return Sentence.Plain(R.string.answer_not_sent)
    val isKnown = exchange.delivery is Delivery.Missed || exchange.delivery is Delivery.Refused
    return exchange.delivery.sentence().takeIf { isKnown } ?: Sentence.Plain(R.string.not_delivered)
}

/** What something is, without its content. */
internal fun Resources.nameOf(kind: ExchangeKind): String =
    when (kind) {
        is ExchangeKind.Text -> getString(R.string.a_text)
        ExchangeKind.Image -> getString(R.string.an_image)
        is ExchangeKind.File -> kind.name
    }
