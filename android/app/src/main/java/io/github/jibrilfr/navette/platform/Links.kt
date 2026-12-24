package io.github.jibrilfr.navette.platform

import android.app.Activity
import android.app.PendingIntent
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.icu.text.IDNA
import android.os.Bundle
import android.widget.Toast
import androidx.core.app.NotificationCompat
import androidx.core.net.toUri
import io.github.jibrilfr.navette.R

/** A link that another device sent. It opens by itself only if the person shared it on purpose, and allows it here. */
object Links {
    private const val LINK_ID = 8

    fun received(
        context: Context,
        device: String,
        address: String,
        isShared: Boolean,
    ) {
        val host = hostOf(address) ?: return
        val choice = LinkChoice(context)
        val answer =
            linkAnswer(
                isShared,
                choice.isOn,
                isInUse = isPhoneInUse(context),
                canOpen = isAppVisible() || choice.isAllowed,
                canOffer = choice.canAsk && !choice.wasOffered,
            )
        if (answer == LinkAnswer.OPEN && open(context, address)) return
        show(context, device, address, host, choice.takeIf { answer == LinkAnswer.SHOW_AND_OFFER })
    }

    /** Returns whether an app could open it. */
    internal fun open(
        context: Context,
        address: String,
    ): Boolean =
        try {
            val view = Intent(Intent.ACTION_VIEW, address.toUri()).addCategory(Intent.CATEGORY_BROWSABLE)
            context.startActivity(view.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            true
        } catch (_: ActivityNotFoundException) {
            false
        }

    /** [offered] is what the person could allow, so that the next ones open by themselves. */
    private fun show(
        context: Context,
        device: String,
        address: String,
        host: String,
        offered: LinkChoice?,
    ) {
        val from = device.ifEmpty { context.getString(R.string.device_without_name) }
        val intent = Intent(context, LinkActivity::class.java).setData(address.toUri())
        val open = PendingIntent.getActivity(context, 0, intent, PendingIntent.FLAG_IMMUTABLE)
        val notification =
            Notifications
                .builder(context, Notifications.LINKS)
                .setContentTitle(context.getString(R.string.link_from, from))
                // The whole address could hold a secret. This is enough to know where it leads.
                .setContentText(host)
                .setContentIntent(open)
                .setAutoCancel(true)
                .addAction(NotificationCompat.Action(0, context.getString(R.string.open), open))
        if (offered != null) {
            val text = context.getString(R.string.links_right_once, host)
            val settings = PendingIntent.getActivity(context, 1, offered.settings(), PendingIntent.FLAG_IMMUTABLE)
            notification
                .setStyle(NotificationCompat.BigTextStyle().bigText(text))
                .addAction(NotificationCompat.Action(0, context.getString(R.string.allow), settings))
            offered.wasOffered = true
        }
        Notifications.showLatest(context, LINK_ID, notification, tagOf(address))
    }

    fun forget(
        context: Context,
        address: String,
    ) = Notifications.hide(context, LINK_ID, tagOf(address))

    private fun tagOf(address: String) = address.hashCode().toString()
}

/** Opens a received link in the browser. Without it, the notification would stay after its button is used. */
class LinkActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val address = intent.dataString
        if (address != null && hostOf(address) != null) {
            Links.forget(this, address)
            if (!Links.open(this, address)) {
                Toast.makeText(applicationContext, R.string.cannot_open_link, Toast.LENGTH_LONG).show()
            }
        }
        finish()
    }
}

/**
 * Where a web address really leads. It is null for anything else, which must not be opened. [toAscii] gives the name
 * that a browser looks for when there are letters of other alphabets, or null if it looks for none.
 */
internal fun hostOf(
    address: String,
    toAscii: (host: String) -> String? = ::lookedUp,
): String? {
    val scheme = address.substringBefore("://", "").lowercase()
    val isClean = address.none { it.isWhitespace() || it.isISOControl() }
    if (scheme !in WEB || !isClean) return null
    // A name before the `@` can look like another site. Browsers read `\` like `/`.
    val host =
        address
            .substringAfter("://")
            .takeWhile { it !in "/\\?#" }
            .substringAfterLast('@')
            .let { if (it.startsWith('[')) it.substringBefore(']') + "]" else it.substringBefore(':') }
    // Letters of another alphabet can look the same: they are shown as they are really called.
    val name = if (host.all { it.code < FIRST_OTHER }) host else toAscii(host)
    return name?.lowercase()?.takeIf(String::isNotEmpty)
}

/** The same rules as the browsers. Those of `java.net` are older: a few letters would lead to another site. */
private fun lookedUp(host: String): String? {
    val rules =
        IDNA.NONTRANSITIONAL_TO_ASCII or IDNA.USE_STD3_RULES or IDNA.CHECK_BIDI or IDNA.CHECK_CONTEXTJ
    val info = IDNA.Info()
    val name = IDNA.getUTS46Instance(rules).nameToASCII(host, StringBuilder(), info)
    return name.toString().takeIf { !info.hasErrors() }
}

private val WEB = setOf("http", "https")

/** The first letter that is not in ASCII. */
private const val FIRST_OTHER = 128
