package io.github.jibrilfr.navette.platform

import android.content.Context
import android.os.SystemClock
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
    private val awake = wakeLock(context)
    private val movement = Movement()
    private val told = Told()

    suspend fun follow() =
        transfers.map { it.isNotEmpty() }.distinctUntilChanged().collectLatest { isActive ->
            if (isActive) followUntilEnd()
        }

    private suspend fun followUntilEnd() {
        try {
            while (true) {
                val followed = transfers.value
                // Android takes it back by itself if this app stops.
                if (movement.isAlive(followed, SystemClock.elapsedRealtime())) awake.acquire(AWAKE)
                tell(lasting(followed, System.currentTimeMillis()))
                delay(PAUSE)
            }
        } finally {
            awake.release()
            tell(emptyList())
        }
    }

    private fun tell(lasting: List<Followed>) {
        for (gone in told.gone(lasting)) Notifications.hide(context, TRANSFER_ID, gone.toString())
        for (one in told.toTell(lasting, SystemClock.elapsedRealtime())) {
            Notifications.show(context, TRANSFER_ID, notification(one.transfer), one.key.toString())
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
                .setOnlyAlertOnce(true)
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

        /** If this app stops, nothing else would take the notification away. Until then, it is shown [AGAIN]. */
        const val FORGOTTEN = 60_000L
    }
}

/** What each notification says now, and since when. */
internal class Told {
    private val told = mutableMapOf<Int, Pair<Transfer, Long>>()

    /** The keys of those that must leave, now that only these transfers last. */
    fun gone(lasting: List<Followed>): Set<Int> {
        val gone = told.keys - lasting.map(Followed::key).toSet()
        told -= gone
        return gone
    }

    /** Those that say something else now, or that Android would soon take away. */
    fun toTell(
        lasting: List<Followed>,
        now: Long,
    ): List<Followed> {
        val changed =
            lasting.filter { one ->
                val (transfer, time) = told[one.key] ?: return@filter true
                transfer != one.transfer || now - time >= AGAIN
            }
        changed.forEach { told[it.key] = it.transfer to now }
        return changed
    }
}

/** Notices when nothing moves anymore: the phone must not stay awake for a file that is stuck. */
internal class Movement {
    private var last = emptyList<Followed>()
    private var movedAt = 0L

    fun isAlive(
        transfers: List<Followed>,
        now: Long,
    ): Boolean {
        if (transfers != last) movedAt = now
        last = transfers
        return now - movedAt < LONGEST
    }
}

/** In milliseconds. */
private const val AGAIN = 30_000L

/** The transfers that last. A notification for the others would leave before anyone could read it. */
internal fun lasting(
    transfers: List<Followed>,
    now: Long,
) = transfers.filter { now - it.since >= LASTING }.take(MOST)

/** In milliseconds. */
private const val LASTING = 3_000L
