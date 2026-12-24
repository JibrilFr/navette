package io.github.jibrilfr.navette.platform

import android.app.DownloadManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.SystemClock
import android.service.notification.StatusBarNotification
import androidx.core.app.NotificationCompat
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.IncomingFile
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** The files that were received and saved. Those that nobody looked at yet are together. */
object FileNotifications {
    /** One file. */
    private const val FILE_ID = 9

    /** The group of those files. */
    private const val ALL_ID = 10

    /** Many files, without any of the others. */
    private const val MANY_ID = 12
    private const val GROUP = "files"

    /** What a notification remembers, if Android stops the app. */
    private const val COUNT = "count"
    private const val NAMES = "names"

    /** In milliseconds. Android throws away what changes more often. */
    private const val STEADY = 1_000L

    private var unseen: Unseen? = null
    private var last: Uri? = null
    private var toldAt = 0L
    private var isPlanned = false

    /** One at a time: each one counts those before. The number of files is checked later in this [scope]. */
    @Synchronized
    fun received(
        context: Context,
        scope: CoroutineScope,
        file: IncomingFile,
        saved: Uri,
    ) {
        val unseen = unseen ?: kept(context).also { unseen = it }
        val (before, wereMany) = Pair(unseen.files, unseen.areMany)
        unseen.add(Unseen.One(file.id, file.name, SystemClock.elapsedRealtime()), displayed(context, unseen))
        last = saved
        if (!unseen.areMany) {
            showOne(context, file, saved, isFirst = unseen.count == 1)
            // Even for the first one: Android puts a group without it with the other notifications of the app.
            if (unseen.count == 1) showAll(context, unseen)
        } else if (!wereMany) {
            showAll(context, unseen)
            before.forEach { Notifications.hide(context, FILE_ID, it.tag) }
            Notifications.hide(context, ALL_ID)
        }
        plan(context, scope)
    }

    private fun plan(
        context: Context,
        scope: CoroutineScope,
    ) {
        if (isPlanned) return
        isPlanned = true
        // Not on the thread of the screens: it may read a picture.
        scope.launch(Dispatchers.IO) {
            delay(STEADY)
            check(context, scope)
        }
    }

    /** Android may have thrown away the last count: it is told again until it is right. */
    @Synchronized
    private fun check(
        context: Context,
        scope: CoroutineScope,
    ) {
        isPlanned = false
        val unseen = unseen ?: return
        // There is none if the person dismissed it meanwhile.
        val told = shown(context, if (unseen.areMany) MANY_ID else ALL_ID).firstOrNull()
        if (told != null && told.notification.extras.getInt(COUNT) != unseen.count) {
            showAll(context, unseen)
            plan(context, scope)
        }
    }

    private fun showOne(
        context: Context,
        file: IncomingFile,
        saved: Uri,
        isFirst: Boolean,
    ) {
        val type = context.contentResolver.getType(saved)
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
                .setSilent(!isFirst)
                .addAction(NotificationCompat.Action(0, context.getString(R.string.open), open))
                .addAction(NotificationCompat.Action(0, context.getString(R.string.share), share))
        if (Thumbnails.isImage(context, saved)) {
            notification.addAction(NotificationActions.copy(context, saved))
            Thumbnails.of(context, saved)?.let { Thumbnails.show(notification, it) }
        }
        Notifications.show(context, FILE_ID, notification, tag = file.id)
    }

    /** What the group says while it is closed, or the only notification if there are many files. */
    private fun showAll(
        context: Context,
        unseen: Unseen,
    ) {
        toldAt = SystemClock.elapsedRealtime()
        val names = unseen.files.map(Unseen.One::name)
        val title = context.resources.getQuantityString(R.plurals.files_received, unseen.count, unseen.count)
        val folder = Intent(DownloadManager.ACTION_VIEW_DOWNLOADS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        val lines = NotificationCompat.InboxStyle().setBigContentTitle(title)
        names.forEach(lines::addLine)
        val kept = Bundle()
        kept.putInt(COUNT, unseen.count)
        kept.putStringArray(NAMES, names.toTypedArray())
        val notification =
            Notifications
                .builder(context, Notifications.FILES)
                .setContentTitle(title)
                .setContentText(names.joinToString())
                .setStyle(lines)
                .setContentIntent(PendingIntent.getActivity(context, 0, folder, PendingIntent.FLAG_IMMUTABLE))
                .setAutoCancel(true)
                .addExtras(kept)
        if (unseen.areMany) {
            // The first file made a sound.
            notification.setSilent(true).setLargeIcon(last?.let { Thumbnails.of(context, it) })
        } else {
            notification
                .setGroup(GROUP)
                .setGroupSummary(true)
                .setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_CHILDREN)
        }
        Notifications.show(context, if (unseen.areMany) MANY_ID else ALL_ID, notification)
    }

    /** The tags of the files that the person can still see. */
    private fun displayed(
        context: Context,
        unseen: Unseen,
    ): Set<String> {
        // Android may not show it yet.
        val isTold = shown(context, MANY_ID).isNotEmpty() || SystemClock.elapsedRealtime() - toldAt < Unseen.MOMENT
        return when {
            !unseen.areMany -> shown(context, FILE_ID).map { it.tag }.toSet()
            isTold -> unseen.files.map(Unseen.One::tag).toSet()
            else -> emptySet()
        }
    }

    /** What was shown before Android stopped the app. */
    private fun kept(context: Context): Unseen {
        val all = shown(context, MANY_ID).firstOrNull()?.notification?.extras
        val names = all?.getStringArray(NAMES)
        if (names != null) return Unseen(names.map { Unseen.One(it, it, 0) }, all.getInt(COUNT) - names.size)
        val name = { one: StatusBarNotification ->
            one.notification.extras
                .getCharSequence(NotificationCompat.EXTRA_TEXT)
                ?.toString()
                .orEmpty()
        }
        return Unseen(shown(context, FILE_ID).map { Unseen.One(it.tag, name(it), 0) })
    }

    private fun shown(
        context: Context,
        id: Int,
    ) = Notifications.shown(context, id)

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
