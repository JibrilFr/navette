package io.github.jibrilfr.navette.platform

import android.content.Context
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import io.github.jibrilfr.navette.core.Transfer
import io.github.jibrilfr.navette.ui.canStop
import io.github.jibrilfr.navette.ui.detail
import io.github.jibrilfr.navette.ui.progress
import io.github.jibrilfr.navette.ui.way
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlin.time.Duration.Companion.seconds

/** Says how far the large files are while the person does something else, and keeps the phone awake until the end. */
class TransferNotifications(
    private val context: Context,
    private val transfers: StateFlow<List<Followed>>,
) {
    private val awake =
        context
            .getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "navette:transfer")
            .apply { setReferenceCounted(false) }

    /** What each notification says now. */
    private val told = mutableMapOf<Int, Transfer>()

    suspend fun follow() =
        transfers.map { it.isNotEmpty() }.distinctUntilChanged().collectLatest { isActive ->
            if (isActive) followUntilEnd()
        }

    private suspend fun followUntilEnd() {
        try {
            while (true) {
                // Android takes it back by itself if this app stops, or if a transfer never ends.
                awake.acquire(AWAKE)
                tell(lasting(transfers.value, System.currentTimeMillis()))
                delay(PAUSE)
            }
        } finally {
            awake.release()
            tell(emptyList())
        }
    }

    private fun tell(lasting: List<Followed>) {
        val keys = lasting.map(Followed::key).toSet()
        for (gone in told.keys - keys) Notifications.hide(context, TRANSFER_ID, gone.toString())
        told.keys.retainAll(keys)
        for ((key, _, transfer) in lasting) {
            if (told[key] == transfer) continue
            told[key] = transfer
            Notifications.show(context, TRANSFER_ID, notification(transfer), key.toString())
        }
    }

    private fun notification(transfer: Transfer): NotificationCompat.Builder {
        val progress = transfer.progress
        val notification =
            Notifications
                .builder(context, Notifications.TRANSFERS)
                .setContentTitle(transfer.name)
                .setContentText(transfer.detail(context))
                .setSubText(transfer.way(context))
                .setProgress(WHOLE, ((progress ?: 0f) * WHOLE).toInt(), progress == null)
                .setCategory(NotificationCompat.CATEGORY_PROGRESS)
                .setContentIntent(Notifications.open(context))
                .setOngoing(true)
                .setShowWhen(false)
                .setTimeoutAfter(FORGOTTEN)
        if (transfer.canStop) notification.addAction(NotificationActions.cancel(context, transfer.id))
        return notification
    }

    private companion object {
        const val TRANSFER_ID = 7
        const val WHOLE = 1000
        val PAUSE = 1.seconds

        /** In milliseconds. */
        const val AWAKE = 30_000L

        /** If this app stops, nothing else would take the notification away. */
        const val FORGOTTEN = 60_000L
    }
}

/** The transfers that last. A notification for the others would leave before anyone could read it. */
internal fun lasting(
    transfers: List<Followed>,
    now: Long,
) = transfers.filter { now - it.since >= LASTING }

/** In milliseconds. */
private const val LASTING = 3_000L
