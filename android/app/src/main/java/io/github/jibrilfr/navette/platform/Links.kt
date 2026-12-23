package io.github.jibrilfr.navette.platform

import android.app.Activity
import android.app.PendingIntent
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.widget.Toast
import androidx.core.app.NotificationCompat
import androidx.core.net.toUri
import io.github.jibrilfr.navette.R
import java.net.IDN

/** A link that another device sent: the person chooses whether to open it. */
object Links {
    private const val LINK_ID = 8

    fun received(
        context: Context,
        device: String,
        address: String,
    ) {
        val host = hostOf(address) ?: return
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
        Notifications.show(context, LINK_ID, notification, tagOf(address))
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
            val view = Intent(Intent.ACTION_VIEW, address.toUri()).addCategory(Intent.CATEGORY_BROWSABLE)
            try {
                startActivity(view.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            } catch (_: ActivityNotFoundException) {
                Toast.makeText(applicationContext, R.string.cannot_open_link, Toast.LENGTH_LONG).show()
            }
        }
        finish()
    }
}

/** Where a web address really leads. It is null for anything else, which must not be opened. */
internal fun hostOf(address: String): String? {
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
    return runCatching { IDN.toASCII(host) }.getOrNull()?.lowercase()?.takeIf(String::isNotEmpty)
}

private val WEB = setOf("http", "https")
