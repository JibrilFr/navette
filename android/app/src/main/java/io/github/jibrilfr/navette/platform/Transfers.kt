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
import kotlinx.coroutines.launch

/** The large files that are on their way, in both directions. */
class Transfers(
    private val session: Session,
) {
    private val steady = SteadyTransfers(::replace)
    private val stopped = Stopped { session.outbox.cancel(it) }
    private val mutableShown = MutableStateFlow(emptyList<Followed>())
    val shown: StateFlow<List<Followed>> = mutableShown.asStateFlow()

    suspend fun follow() =
        combine(session.shown, session.outbox.copies.shown, stopped.ids, ::Sources).collectLatest { sources ->
            do {
                val now = System.currentTimeMillis()
                val followed = steady.update(sources.transfers, now, sources::isOver)
                mutableShown.value = followed.filter { it.transfer.id !in sources.stopped }
                val next = steady.nextChange(now)
                delay(next ?: 0)
            } while (next != null)
        }

    /** The person stops it: it leaves the screen at once, unless it cannot be stopped. */
    suspend fun cancel(transfer: String) = stopped.stop(transfer)

    private fun replace(
        before: String,
        after: String,
    ) {
        // The person stopped it between its copy and its departure.
        if (stopped.rename(before, after)) session.scope.launch { cancel(after) }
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
