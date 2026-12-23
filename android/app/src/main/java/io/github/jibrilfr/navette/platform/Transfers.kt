package io.github.jibrilfr.navette.platform

import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.Shown
import io.github.jibrilfr.navette.core.Transfer
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import java.util.concurrent.ConcurrentHashMap

/** The large files that are on their way, in both directions. */
class Transfers(
    private val session: Session,
) {
    private val steady = SteadyTransfers(::replace)
    private val stopped = MutableStateFlow(emptySet<String>())

    /** What the core calls a file that was copied first. */
    private val names = ConcurrentHashMap<String, String>()
    private val mutableShown = MutableStateFlow(emptyList<Followed>())
    val shown: StateFlow<List<Followed>> = mutableShown.asStateFlow()

    suspend fun follow() =
        combine(session.shown, session.outbox.copies.shown, stopped, ::Sources).collectLatest { sources ->
            do {
                val now = System.currentTimeMillis()
                val followed = steady.update(sources.transfers, now, sources::isOver)
                mutableShown.value = followed.filter { it.transfer.id !in sources.stopped }
                val next = steady.nextChange(now)
                delay(next ?: 0)
            } while (next != null)
        }

    /** The person stops it: it leaves the screen at once. */
    suspend fun cancel(transfer: String) {
        stopped.update { it + transfer }
        val name = names[transfer] ?: transfer
        stopped.update { it + name }
        session.outbox.cancel(name)
    }

    private fun replace(
        before: String,
        after: String,
    ) {
        names[before] = after
        // The person stopped it between its copy and its departure.
        if (before in stopped.value) session.scope.launch { cancel(after) }
    }

    private class Sources(
        shown: Shown,
        copies: List<Transfer>,
        val stopped: Set<String>,
    ) {
        private val history = shown.history
        val transfers = copies + shown.state?.transfers.orEmpty()

        /** A copy that was stopped is kept for a moment: the core may already be given the file. */
        fun isOver(
            transfer: Transfer,
            since: Long,
        ) = (transfer.id in stopped && !Copies.isCopy(transfer.id)) || hasEnded(transfer, since, history)
    }
}
