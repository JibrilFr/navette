package io.github.jibrilfr.navette.platform

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import androidx.annotation.StringRes
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import io.github.jibrilfr.navette.MainActivity
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.IncomingFile
import io.github.jibrilfr.navette.core.LinkState
import io.github.jibrilfr.navette.core.Network
import io.github.jibrilfr.navette.core.Problem
import io.github.jibrilfr.navette.phone.RingingNotification

/** The notifications. None of them shows a content. */
object Notifications {
    /** Its own channel, so that the person can hide it without hiding the others. */
    const val CONNECTION = "connection"
    private const val FILES = "files"
    const val PROBLEMS = "problems"
    const val TRANSFERS = "on-the-way"
    const val CONNECTION_ID = 1
    private const val FIRST_FILE_ID = 1000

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
                channel(context, PROBLEMS, R.string.channel_problems, NotificationManager.IMPORTANCE_DEFAULT),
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
        val send = PendingIntent.getActivity(context, 1, SendActivity.intent(context), PendingIntent.FLAG_IMMUTABLE)
        return builder(context, CONNECTION)
            .setContentTitle(text)
            .setContentIntent(open(context))
            .setOngoing(true)
            .setSilent(true)
            .setPriority(NotificationCompat.PRIORITY_MIN)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_DEFERRED)
            .addAction(R.drawable.ic_stat_navette, context.getString(R.string.send_clipboard), send)
            .build()
    }

    fun fileReceived(
        context: Context,
        file: IncomingFile,
        saved: Uri,
    ) {
        val view =
            Intent(Intent.ACTION_VIEW)
                .setDataAndType(saved, context.contentResolver.getType(saved))
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        val chooser = Intent.createChooser(view, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        val id = fileId(file)
        val from = file.device.ifEmpty { context.getString(R.string.device_without_name) }
        val intent = PendingIntent.getActivity(context, id, chooser, PendingIntent.FLAG_IMMUTABLE)
        val notification =
            builder(context, FILES)
                .setContentTitle(context.getString(R.string.file_received, from))
                .setContentText(file.name)
                .setContentIntent(intent)
                .setAutoCancel(true)
        show(context, id, notification)
    }

    private fun fileId(file: IncomingFile) = FIRST_FILE_ID + (file.id.hashCode() and Short.MAX_VALUE.toInt())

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

    internal fun hide(
        context: Context,
        id: Int,
        tag: String? = null,
    ) = NotificationManagerCompat.from(context).cancel(tag, id)
}

internal fun channel(
    context: Context,
    id: String,
    @StringRes name: Int,
    importance: Int,
) = NotificationChannel(id, context.getString(name), importance)
