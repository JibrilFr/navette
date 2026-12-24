package io.github.jibrilfr.navette.platform

import android.app.DownloadManager
import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.net.Uri
import android.util.Log
import android.util.Size
import androidx.core.app.NotificationCompat
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.IncomingFile

/** The files that were received and saved. Those that nobody looked at yet are together. */
object FileNotifications {
    private const val FILE_ID = 9
    private const val ALL_ID = 10
    private const val GROUP = "files"
    private const val THUMBNAIL = 640

    /** One at a time: each one counts those before. */
    @Synchronized
    fun received(
        context: Context,
        file: IncomingFile,
        saved: Uri,
    ) {
        val before = waiting(context).filter { it.tag != file.id }.map { it.notification }
        val type = context.contentResolver.getType(saved)
        val isImage = type?.startsWith("image/") == true
        val from = file.device.ifEmpty { context.getString(R.string.device_without_name) }
        val open = chooser(context, saved, Intent(Intent.ACTION_VIEW).setDataAndType(saved, type))
        val sending = Intent(Intent.ACTION_SEND).setType(type).putExtra(Intent.EXTRA_STREAM, saved)
        val share = chooser(context, saved, sending)
        val notification =
            Notifications
                .builder(context, Notifications.FILES)
                .setContentTitle(context.getString(R.string.file_received, from))
                .setContentText(file.name)
                .setContentIntent(open)
                .setAutoCancel(true)
                .setGroup(GROUP)
                // Several files in a row make a sound only once.
                .setSilent(before.isNotEmpty())
                .addAction(NotificationCompat.Action(0, context.getString(R.string.open), open))
                .addAction(NotificationCompat.Action(0, context.getString(R.string.share), share))
        if (isImage) {
            notification.addAction(NotificationActions.copy(context, saved))
            thumbnail(context, saved)?.let { showImage(notification, it) }
        }
        Notifications.show(context, FILE_ID, notification, tag = file.id)
        // Even for the first one: Android puts a group without it with the other notifications of the app.
        showAll(context, listOf(file.name) + before.map(::nameIn))
    }

    /** What the group says while it is closed. */
    private fun showAll(
        context: Context,
        names: List<String>,
    ) {
        val title = context.resources.getQuantityString(R.plurals.files_received, names.size, names.size)
        val folder = Intent(DownloadManager.ACTION_VIEW_DOWNLOADS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        val lines = NotificationCompat.InboxStyle().setBigContentTitle(title)
        names.forEach(lines::addLine)
        val notification =
            Notifications
                .builder(context, Notifications.FILES)
                .setContentTitle(title)
                .setContentText(names.joinToString())
                .setStyle(lines)
                .setContentIntent(PendingIntent.getActivity(context, 0, folder, PendingIntent.FLAG_IMMUTABLE))
                .setAutoCancel(true)
                .setGroup(GROUP)
                .setGroupSummary(true)
                .setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_CHILDREN)
        Notifications.show(context, ALL_ID, notification)
    }

    private fun waiting(context: Context) =
        context.getSystemService(NotificationManager::class.java).activeNotifications.filter { it.id == FILE_ID }

    private fun nameIn(notification: Notification) =
        notification.extras
            .getCharSequence(Notification.EXTRA_TEXT)
            ?.toString()
            .orEmpty()

    private fun showImage(
        notification: NotificationCompat.Builder,
        image: Bitmap,
    ) {
        val large = NotificationCompat.BigPictureStyle().bigPicture(image)
        // Once open, the image is shown only once.
        notification.setLargeIcon(image).setStyle(large.bigLargeIcon(null as Bitmap?))
    }

    private fun thumbnail(
        context: Context,
        image: Uri,
    ): Bitmap? =
        // Whatever another device calls an image may not be one.
        runCatching { context.contentResolver.loadThumbnail(image, Size(THUMBNAIL, THUMBNAIL), null) }
            .onFailure { Log.w("Navette", "no thumbnail: ${it::class.simpleName}") }
            .getOrNull()

    private fun chooser(
        context: Context,
        saved: Uri,
        intent: Intent,
    ): PendingIntent {
        intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        val chooser = Intent.createChooser(intent, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        // Android tells apart the intents by their data, and a chooser has none.
        val code = listOf(intent.action, saved.toString()).hashCode()
        return PendingIntent.getActivity(context, code, chooser, PendingIntent.FLAG_IMMUTABLE)
    }
}
