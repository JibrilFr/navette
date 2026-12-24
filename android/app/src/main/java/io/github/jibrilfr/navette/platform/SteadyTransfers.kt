package io.github.jibrilfr.navette.platform

import io.github.jibrilfr.navette.core.Exchange
import io.github.jibrilfr.navette.core.ExchangeKind
import io.github.jibrilfr.navette.core.Transfer
import io.github.jibrilfr.navette.core.TransferStage
import io.github.jibrilfr.navette.isOver

/** A transfer as the person sees it. Its [key] stays the same from the copy of the file to its verification. */
data class Followed(
    val key: Int,
    /** When it started, in milliseconds. */
    val since: Long,
    val transfer: Transfer,
)

/**
 * Keeps the transfers steady for the person who looks at them. The core only gives those that move: one can stop for a
 * moment, then go on. It neither blinks nor starts again from the beginning.
 *
 * A file is copied before the core knows it, which gives it another identifier: [onReplace] is given both.
 */
internal class SteadyTransfers(
    private val onReplace: (before: String, after: String) -> Unit,
) {
    private class Known(
        val key: Int,
        var transfer: Transfer,
        val since: Long,
    ) {
        var seenAt = since
        var isAway = false

        /** When it came back after a pause. */
        var backAt: Long? = null
    }

    private val known = mutableListOf<Known>()
    private var last = 0

    /** Returns what to show. [isOver] tells whether a transfer that is not given anymore ended since it was known. */
    fun update(
        moving: List<Transfer>,
        now: Long,
        isOver: (transfer: Transfer, since: Long) -> Boolean,
    ): List<Followed> {
        val ids = moving.map(Transfer::id).toSet()
        for (one in known.filter { it.transfer.id !in ids }) {
            one.isAway = true
            one.transfer = one.transfer.copy(speed = 0u)
        }
        moving.forEach { see(it, now) }
        known.removeAll { it.isAway && (isOver(it.transfer, it.since) || isForgotten(it, now)) }
        return known.filter { !it.isAway || left(it, now) > 0 }.map { Followed(it.key, it.since, it.transfer) }
    }

    /** In how long something that does not move anymore must leave the screen. */
    fun nextChange(now: Long): Long? =
        known
            .filter { it.isAway }
            .map { left(it, now) }
            .filter { it > 0 }
            .minOrNull()

    private fun see(
        transfer: Transfer,
        now: Long,
    ) {
        val same = known.find { it.transfer.id == transfer.id }
        val one = same ?: copyOf(transfer) ?: Known(++last, transfer, now).also(known::add)
        if (one.isAway && same != null) one.backAt = now
        one.isAway = false
        one.seenAt = now
        val before = one.transfer
        val isBehind = transfer.stage == before.stage && transfer.length == before.length && transfer.done < before.done
        // Just after a pause, the other device has not said yet what it already has.
        val isCatchingUp = one.backAt?.let { now - it < CATCHING_UP } ?: false
        one.transfer = if (isBehind && isCatchingUp) transfer.copy(done = before.done, speed = 0u) else transfer
    }

    /** The copy that just ended, if it is the one of this file. The files leave in the order they were copied. */
    private fun copyOf(transfer: Transfer): Known? {
        if (!transfer.isSent || Copies.isCopy(transfer.id)) return null
        val copy =
            known.find { it.isAway && Copies.isCopy(it.transfer.id) && it.transfer.name == transfer.name }
        if (copy != null) onReplace(copy.transfer.id, transfer.id)
        return copy
    }

    /** Nothing goes on from a preparation that stopped. */
    private fun isForgotten(
        one: Known,
        now: Long,
    ) = if (one.transfer.stage == TransferStage.PREPARING) left(one, now) <= 0 else now - one.seenAt > FORGOTTEN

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
        // There is no exchange before the file leaves. Later, there is none if the person already forgot it.
        history.find { it.id == transfer.id }?.delivery?.isOver ?: (transfer.stage != TransferStage.PREPARING)
    } else {
        history.any {
            val name = (it.kind as? ExchangeKind.File)?.name
            !it.isSent && name == transfer.name && it.time.toLong() >= since
        }
    }
