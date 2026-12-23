package io.github.jibrilfr.navette.platform

import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.Shown
import io.github.jibrilfr.navette.core.Transfer
import io.github.jibrilfr.navette.core.TransferStage
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.update

/** The large files that are on their way, in both directions. */
class Transfers(
    private val session: Session,
) {
    private val steady = SteadyTransfers()
    private val stopped = MutableStateFlow(emptySet<String>())
    private val mutableShown = MutableStateFlow(emptyList<Transfer>())
    val shown: StateFlow<List<Transfer>> = mutableShown.asStateFlow()

    suspend fun follow() =
        combine(session.shown, session.outbox.copies.shown, stopped, ::Sources).collectLatest { sources ->
            do {
                val now = System.currentTimeMillis()
                mutableShown.value =
                    steady.update(sources.transfers(), now) { transfer, since ->
                        transfer.id in sources.stopped || hasEnded(transfer, since, sources.shown.history)
                    }
                val next = steady.nextChange(now)
                delay(next ?: 0)
            } while (next != null)
        }

    /** The person stops it: it leaves the screen at once. */
    suspend fun cancel(transfer: Transfer) {
        stopped.update { it + transfer.id }
        session.outbox.cancel(transfer.id)
    }

    private class Sources(
        val shown: Shown,
        val copies: List<Transfer>,
        val stopped: Set<String>,
    ) {
        fun transfers() = joined(copies, shown.state?.transfers.orEmpty()).filter { it.id !in stopped }
    }
}

/** A file is copied, then prepared by the core: it is the same one for the person. */
internal fun joined(
    copies: List<Transfer>,
    transfers: List<Transfer>,
): List<Transfer> {
    val prepared = transfers.filter { it.stage == TransferStage.PREPARING }.map { it.name to it.device }
    return copies.filter { (it.name to it.device) !in prepared } + transfers
}
