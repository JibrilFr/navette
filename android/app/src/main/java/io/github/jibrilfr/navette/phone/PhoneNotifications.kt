package io.github.jibrilfr.navette.phone

import android.app.Notification
import android.app.PendingIntent
import android.app.RemoteInput
import android.content.Intent
import android.os.Bundle
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import android.util.Log
import io.github.jibrilfr.navette.NavetteApp
import io.github.jibrilfr.navette.core.Message
import io.github.jibrilfr.navette.core.Notification as SharedNotification

/** Shows on the computers the notifications of the apps that the person chose. */
class PhoneNotifications : NotificationListenerService() {
    /** What was shared, by key: apps often post the same thing again. */
    private val shared = mutableMapOf<String, SharedNotification>()
    private val link get() = (application as NavetteApp).session.phone

    override fun onListenerConnected() {
        current = this
    }

    override fun onListenerDisconnected() {
        current = null
        synchronized(shared) { shared.clear() }
    }

    override fun onNotificationPosted(posted: StatusBarNotification) {
        if (posted.packageName == packageName || !isMessage(posted)) return
        Frequencies.count(this, posted.packageName)
        val notification = if (isShared(posted.packageName)) read(posted) else null
        val before = notification?.let { synchronized(shared) { shared.put(posted.key, it) } }
        if (notification != null && notification != before) link.tell(Message.Notification(notification))
    }

    private fun isShared(app: String): Boolean {
        val choices = link.store.choices.value
        return choices.shares(app)
    }

    override fun onNotificationRemoved(removed: StatusBarNotification) {
        val wasShared = synchronized(shared) { shared.remove(removed.key) != null }
        if (wasShared) link.tell(Message.NotificationGone(removed.key))
    }

    private fun read(posted: StatusBarNotification): SharedNotification? {
        val extras = posted.notification.extras
        val title = extras.text(Notification.EXTRA_TITLE)
        val text = extras.text(Notification.EXTRA_BIG_TEXT).ifEmpty { extras.text(Notification.EXTRA_TEXT) }
        if (title.isEmpty() && text.isEmpty()) return null
        val name = appName(this, posted.packageName)
        return SharedNotification(posted.key, posted.packageName, name, title, text, replyTo(posted) != null)
    }

    private fun answer(
        key: String,
        text: String,
    ) {
        val app = synchronized(shared) { shared[key] }?.app
        val isWanted = text.isNotBlank() && app != null && isShared(app)
        val posted = if (isWanted) getActiveNotifications(arrayOf(key)).orEmpty().firstOrNull() else null
        val action = posted?.let(::replyTo) ?: return
        val intent = Intent().addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        val inputs = action.remoteInputs
        val field = inputs.first(RemoteInput::getAllowFreeFormInput)
        RemoteInput.addResultsToIntent(inputs, intent, Bundle().apply { putCharSequence(field.resultKey, text) })
        try {
            action.actionIntent.send(this, 0, intent)
        } catch (problem: PendingIntent.CanceledException) {
            Log.w("Navette", "not answered: ${problem::class.simpleName}")
        }
    }

    companion object {
        @Volatile private var current: PhoneNotifications? = null

        /** Answers a notification that was shared, as if the person wrote on the phone. */
        fun reply(
            key: String,
            text: String,
        ) {
            current?.answer(key, text)
        }
    }
}

/** Whether it tells something: not a music player, a download, or the summary of a group. */
internal fun isMessage(posted: StatusBarNotification): Boolean {
    val notification = posted.notification
    val isSummary = notification.flags and Notification.FLAG_GROUP_SUMMARY != 0
    val isLocal = notification.flags and Notification.FLAG_LOCAL_ONLY != 0
    val hasProgress = notification.extras.getInt(Notification.EXTRA_PROGRESS_MAX) > 0
    return posted.isClearable && !isSummary && !isLocal && !hasProgress
}

internal fun replyTo(posted: StatusBarNotification): Notification.Action? =
    posted.notification.actions.orEmpty().firstOrNull { action ->
        action.remoteInputs.orEmpty().any(RemoteInput::getAllowFreeFormInput)
    }

internal fun Bundle.text(name: String) = getCharSequence(name)?.toString().orEmpty().trim()
