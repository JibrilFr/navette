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
import android.provider.Settings
import androidx.annotation.StringRes
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import io.github.jibrilfr.navette.MainActivity
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.IncomingFile
import io.github.jibrilfr.navette.core.LinkState
import io.github.jibrilfr.navette.core.Network
import io.github.jibrilfr.navette.phone.RingingNotification

/** The notifications. None of them shows a content. */
object Notifications {
    /** Its own channel, so that the person can hide it without hiding the others. */
    const val CONNECTION = "connection"
    private const val FILES = "files"
    private const val PROBLEMS = "problems"
    const val CONNECTION_ID = 1
    private const val NOT_DELIVERED_ID = 2
    private const val COPY_FAILED_ID = 3
    private const val FIRST_FILE_ID = 1000

    fun createChannels(context: Context) {
        val manager = context.getSystemService(NotificationManager::class.java)
        val connection = channel(context, CONNECTION, R.string.channel_connection, NotificationManager.IMPORTANCE_MIN)
        connection.setShowBadge(false)
        manager.createNotificationChannels(
            listOf(
                connection,
                channel(context, FILES, R.string.channel_files, NotificationManager.IMPORTANCE_DEFAULT),
                channel(context, PROBLEMS, R.string.channel_problems, NotificationManager.IMPORTANCE_DEFAULT),
                RingingNotification.channel(context),
            ),
        )
    }

    /** Whether the permanent notification is shown: the person can turn off its channel alone. */
    fun isConnectionShown(context: Context): Boolean {
        val manager = context.getSystemService(NotificationManager::class.java)
        val channel = manager.getNotificationChannel(CONNECTION)
        return manager.areNotificationsEnabled() && channel?.importance != NotificationManager.IMPORTANCE_NONE
    }

    /** Opens the settings of the permanent notification alone. */
    fun openConnectionSettings(context: Context) =
        context.startActivity(
            Intent(Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS)
                .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
                .putExtra(Settings.EXTRA_CHANNEL_ID, CONNECTION),
        )

    fun connection(
        context: Context,
        network: Network?,
    ): Notification {
        val others = network?.devices.orEmpty().count { it.isConnected && !it.isThis }
        val text =
            when {
                others > 0 -> context.resources.getQuantityString(R.plurals.connected_to, others, others)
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

    fun fileNotSaved(
        context: Context,
        file: IncomingFile,
    ) {
        val notification = problem(context, R.string.file_not_saved).setContentText(file.name)
        show(context, fileId(file), notification)
    }

    fun notDelivered(context: Context) = show(context, NOT_DELIVERED_ID, problem(context, R.string.not_delivered))

    fun copyFailed(context: Context) = show(context, COPY_FAILED_ID, problem(context, R.string.copy_failed))

    private fun fileId(file: IncomingFile) = FIRST_FILE_ID + (file.id.hashCode() and Short.MAX_VALUE.toInt())

    private fun problem(
        context: Context,
        @StringRes text: Int,
    ) = builder(context, PROBLEMS)
        .setContentTitle(context.getString(text))
        .setContentIntent(open(context))
        .setAutoCancel(true)

    internal fun builder(
        context: Context,
        channel: String,
    ) = NotificationCompat
        .Builder(context, channel)
        .setSmallIcon(R.drawable.ic_stat_navette)
        .setColor(ContextCompat.getColor(context, R.color.brand))

    private fun open(context: Context): PendingIntent {
        val intent = Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
        return PendingIntent.getActivity(context, 0, intent, PendingIntent.FLAG_IMMUTABLE)
    }

    internal fun show(
        context: Context,
        id: Int,
        notification: NotificationCompat.Builder,
        change: (Notification) -> Unit = {},
    ) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            val state = ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS)
            if (state != PackageManager.PERMISSION_GRANTED) return
        }
        NotificationManagerCompat.from(context).notify(id, notification.build().also(change))
    }
}

internal fun channel(
    context: Context,
    id: String,
    @StringRes name: Int,
    importance: Int,
) = NotificationChannel(id, context.getString(name), importance)
