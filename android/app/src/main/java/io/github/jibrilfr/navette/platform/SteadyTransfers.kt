package io.github.jibrilfr.navette.platform

import io.github.jibrilfr.navette.core.Exchange
import io.github.jibrilfr.navette.core.ExchangeKind
import io.github.jibrilfr.navette.core.Transfer
import io.github.jibrilfr.navette.core.TransferStage
import io.github.jibrilfr.navette.isOver

/**
 * Keeps the transfers steady for the person who looks at them. The core only gives those that move: one can stop for a
 * moment, then go on. It neither blinks nor starts again from the beginning.
 */
internal class SteadyTransfers {
    private class Known(
        var transfer: Transfer,
        val since: Long,
    ) {
        var seenAt = since
        var isAway = false

        /** When it came back after a pause. */
        var backAt: Long? = null
    }

    private val known = LinkedHashMap<String, Known>()

    /** Returns what to show. [isOver] tells whether a transfer that is not given anymore ended since it was known. */
    fun update(
        moving: List<Transfer>,
        now: Long,
        isOver: (transfer: Transfer, since: Long) -> Boolean,
    ): List<Transfer> {
        moving.forEach { see(it, now) }
        val ids = moving.map(Transfer::id).toSet()
        val gone = known.filterKeys { it !in ids }
        for ((id, one) in gone) {
            one.isAway = true
            one.transfer = one.transfer.copy(speed = 0u)
            if (isOver(one.transfer, one.since) || now - one.seenAt > FORGOTTEN) known.remove(id)
        }
        return known.values.filter { !it.isAway || left(it, now) > 0 }.map(Known::transfer)
    }

    /** In how long something that does not move anymore must leave the screen. */
    fun nextChange(now: Long): Long? =
        known.values
            .filter { it.isAway }
            .map { left(it, now) }
            .filter { it > 0 }
            .minOrNull()

    private fun see(
        transfer: Transfer,
        now: Long,
    ) {
        val one = known.getOrPut(transfer.id) { Known(transfer, now) }
        if (one.isAway) one.backAt = now
        one.isAway = false
        one.seenAt = now
        val before = one.transfer
        val isBehind = transfer.stage == before.stage && transfer.length == before.length && transfer.done < before.done
        // Just after a pause, the other device has not said yet what it already has.
        val isCatchingUp = one.backAt?.let { now - it < CATCHING_UP } ?: false
        one.transfer = if (isBehind && isCatchingUp) transfer.copy(done = before.done, speed = 0u) else transfer
    }

    private fun left(
        one: Known,
        now: Long,
    ) = one.seenAt + (if (one.transfer.stage == TransferStage.PREPARING) SHORT else LONG) - now

    private companion object {
        /** In milliseconds. */
        const val SHORT = 1_500L
        const val LONG = 10_000L
        const val CATCHING_UP = 5_000L
        const val FORGOTTEN = 60 * 60 * 1000L
    }
}

/** Whether a transfer ended, according to the recent exchanges. */
internal fun hasEnded(
    transfer: Transfer,
    since: Long,
    history: List<Exchange>,
): Boolean =
    if (transfer.isSent) {
        // What is not there anymore was forgotten by the person, or was only a copy on this device.
        history.find { it.id == transfer.id }?.delivery?.isOver ?: true
    } else {
        history.any {
            !it.isSent && (it.kind as? ExchangeKind.File)?.name == transfer.name && it.time.toLong() >= since
        }
    }
