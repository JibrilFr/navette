package io.github.jibrilfr.navette

import android.content.Context
import androidx.core.content.edit
import io.github.jibrilfr.navette.core.Failure
import io.github.jibrilfr.navette.core.isRelayOld
import io.github.jibrilfr.navette.core.updateRelay
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.time.Duration.Companion.days

/** What is known of the relay. */
data class RelayNews(
    /** The address of the relay, if this app contains a more recent one. */
    val old: String? = null,
    /** The person does not want to read it again today. */
    val isClosed: Boolean = false,
    val step: Step = Step.NONE,
) {
    enum class Step { NONE, UPDATING, UPDATED }

    fun isOld(relay: String?) = relay != null && old == relay

    /** Whether the home screen says it. */
    fun isAnnounced(relay: String?) = isOld(relay) && !isClosed
}

/** Looks once a day whether the relay is as recent as this app, and updates it. */
class RelayCare(
    context: Context,
    private val scope: CoroutineScope,
) {
    private val kept = context.getSharedPreferences("relay", Context.MODE_PRIVATE)
    private val mutableNews = MutableStateFlow(RelayNews(kept.getString(OLD, null), kept.getBoolean(CLOSED, false)))
    val news: StateFlow<RelayNews> = mutableNews.asStateFlow()
    private val isLooking = AtomicBoolean(false)

    /** The person looks at the home screen, connected to this [relay]. */
    fun look(relay: String) {
        // Another network can have another relay.
        val last = if (kept.getString(CHECKED, null) == relay) kept.getLong(CHECKED_AT, 0) else 0
        if (!isDue(last, System.currentTimeMillis(), 1.days) || !isLooking.compareAndSet(false, true)) return
        scope.launch(Dispatchers.IO) {
            try {
                found(relay, isRelayOld(relay))
            } catch (_: Failure) {
                // The next opening tries again.
            } finally {
                isLooking.set(false)
            }
        }
    }

    private fun found(
        relay: String,
        isOld: Boolean,
    ) {
        kept.edit {
            putString(CHECKED, relay)
            putLong(CHECKED_AT, System.currentTimeMillis())
            putString(OLD, relay.takeIf { isOld })
            putBoolean(CLOSED, false)
        }
        mutableNews.update { it.copy(old = relay.takeIf { isOld }, isClosed = false) }
    }

    fun close() {
        kept.edit { putBoolean(CLOSED, true) }
        mutableNews.update { it.copy(isClosed = true) }
    }

    /** It goes on if the screen is turned or left. The [key] is not kept. */
    suspend fun update(
        key: String,
        relay: String,
    ) {
        if (news.value.step == RelayNews.Step.UPDATING) return
        mutableNews.update { it.copy(step = RelayNews.Step.UPDATING) }
        val task =
            scope.async(Dispatchers.IO) {
                var step = RelayNews.Step.NONE
                try {
                    updateRelay(key, relay)
                    found(relay, isOld = false)
                    step = RelayNews.Step.UPDATED
                } finally {
                    mutableNews.update { it.copy(step = step) }
                }
            }
        task.await()
    }

    /** The person has read that it worked. */
    fun finish() =
        mutableNews.update { if (it.step == RelayNews.Step.UPDATED) it.copy(step = RelayNews.Step.NONE) else it }

    private companion object {
        const val CHECKED = "checked"
        const val CHECKED_AT = "checked-at"
        const val OLD = "old"
        const val CLOSED = "closed"
    }
}
