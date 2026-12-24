package io.github.jibrilfr.navette.platform

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.annotation.StringRes
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import io.github.jibrilfr.navette.MainActivity
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.LinkState
import io.github.jibrilfr.navette.core.Network
import io.github.jibrilfr.navette.core.Problem
import io.github.jibrilfr.navette.phone.RingingNotification

/** The notifications. None of them shows a text that was copied. */
object Notifications {
    /** Its own channel, so that the person can hide it without hiding the others. */
    const val CONNECTION = "connection"
    const val FILES = "files"
    const val LINKS = "links"
    const val PHOTOS = "photos"
    const val PROBLEMS = "problems"
    const val TRANSFERS = "on-the-way"
    const val UPDATES = "updates"
    const val CONNECTION_ID = 1

    fun createChannels(context: Context) {
        val manager = context.getSystemService(NotificationManager::class.java)
        val connection = channel(context, CONNECTION, R.string.channel_connection, NotificationManager.IMPORTANCE_MIN)
        connection.setShowBadge(false)
        // Among the silent ones, Android would put it with the connection, and hide how far it is.
        val transfers = channel(context, TRANSFERS, R.string.channel_transfers, NotificationManager.IMPORTANCE_DEFAULT)
        transfers.setSound(null, null)
        transfers.enableVibration(false)
        transfers.setShowBadge(false)
        manager.createNotificationChannels(
            listOf(
                connection,
                channel(context, FILES, R.string.channel_files, NotificationManager.IMPORTANCE_DEFAULT),
                transfers,
                channel(context, LINKS, R.string.channel_links, NotificationManager.IMPORTANCE_DEFAULT),
                // The person has just asked for it on the computer: they look for it now.
                channel(context, PHOTOS, R.string.channel_photos, NotificationManager.IMPORTANCE_HIGH),
                channel(context, PROBLEMS, R.string.channel_problems, NotificationManager.IMPORTANCE_DEFAULT),
                channel(context, UPDATES, R.string.channel_updates, NotificationManager.IMPORTANCE_LOW),
                RingingNotification.channel(context),
            ),
        )
    }

    fun connection(
        context: Context,
        network: Network?,
    ): Notification {
        val others = network?.devices.orEmpty().count { it.isConnected && !it.isThis }
        val text =
            when {
                Problem.REMOVED in network?.problems.orEmpty() -> context.getString(R.string.headline_removed)
                others > 0 -> context.resources.getQuantityString(R.plurals.connected_to, others, others)
                Problem.REFUSED in network?.problems.orEmpty() -> context.getString(R.string.refused_by_relay)
                network?.link == LinkState.Connected -> context.getString(R.string.connected)
                network?.link == LinkState.Local -> context.getString(R.string.headline_nobody)
                else -> context.getString(R.string.waiting_for_network)
            }
        val notification = builder(context, CONNECTION)
        if (canSend(network)) {
            val send = PendingIntent.getActivity(context, 1, SendActivity.intent(context), PendingIntent.FLAG_IMMUTABLE)
            notification.addAction(R.drawable.ic_stat_navette, context.getString(R.string.send_clipboard), send)
        }
        return notification
            .setContentTitle(text)
            .setContentIntent(open(context))
            .setOngoing(true)
            .setSilent(true)
            .setPriority(NotificationCompat.PRIORITY_MIN)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_DEFERRED)
            .build()
    }

    internal fun builder(
        context: Context,
        channel: String,
    ) = NotificationCompat
        .Builder(context, channel)
        .setSmallIcon(R.drawable.ic_stat_navette)
        .setColor(ContextCompat.getColor(context, R.color.brand))

    internal fun open(context: Context): PendingIntent {
        val intent = Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
        return PendingIntent.getActivity(context, 0, intent, PendingIntent.FLAG_IMMUTABLE)
    }

    internal fun show(
        context: Context,
        id: Int,
        notification: NotificationCompat.Builder,
        tag: String? = null,
        change: (Notification) -> Unit = {},
    ) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            val state = ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS)
            if (state != PackageManager.PERMISSION_GRANTED) return
        }
        NotificationManagerCompat.from(context).notify(tag, id, notification.build().also(change))
    }

    /** The same, but what this app says is never too much for Android: the oldest ones with this [id] leave. */
    internal fun showLatest(
        context: Context,
        id: Int,
        notification: NotificationCompat.Builder,
        tag: String,
    ) {
        show(context, id, notification, tag)
        shown(context, id).filter { it.tag != tag }.drop(MOST - 1).forEach { hide(context, id, it.tag) }
    }

    /** Those that the person can see, from the newest. Android needs a moment for the last ones. */
    internal fun shown(
        context: Context,
        id: Int,
    ) = context
        .getSystemService(NotificationManager::class.java)
        .activeNotifications
        .filter { it.id == id }
        .sortedByDescending { it.postTime }

    internal fun hide(
        context: Context,
        id: Int,
        tag: String? = null,
    ) = NotificationManagerCompat.from(context).cancel(tag, id)
}

/**
 * How many notifications of one kind are shown at most. After a few dozens of them, Android refuses all those that this
 * app gives, even the ones that matter most.
 */
internal const val MOST = 8

/** Whether what is sent now can reach another device, even later. */
internal fun canSend(network: Network?): Boolean =
    network != null && Problem.REMOVED !in network.problems && network.devices.any { !it.isThis }

internal fun channel(
    context: Context,
    id: String,
    @StringRes name: Int,
    importance: Int,
) = NotificationChannel(id, context.getString(name), importance)
