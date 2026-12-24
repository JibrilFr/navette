package io.github.jibrilfr.navette.ui

import android.content.Context
import android.text.format.Formatter
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.Transfer
import io.github.jibrilfr.navette.core.TransferStage

/** How far a transfer is, from 0 to 1. It is null before it leaves: its steps would each start from the beginning. */
internal val Transfer.progress: Float?
    get() {
        if (length == 0uL || stage == TransferStage.PREPARING) return null
        return (done.toDouble() / length.toDouble()).toFloat().coerceIn(0f, 1f)
    }

/** The person can stop it, except at the very end: it is then already there. */
internal val Transfer.canStop: Boolean get() = stage != TransferStage.CHECKING

/** What a transfer is doing. */
internal fun Transfer.detail(context: Context): String =
    when (stage) {
        TransferStage.PREPARING -> {
            context.getString(R.string.preparing)
        }

        TransferStage.CHECKING -> {
            context.getString(R.string.checking)
        }

        TransferStage.MOVING -> {
            val (now, total) = listOf(done, length).map { size(context, it) }
            when {
                // Android would write "0 byte(s)".
                done == 0uL -> total

                speed == 0uL -> context.getString(R.string.transfer_done, now, total)

                else -> context.getString(R.string.transfer_speed, now, total, size(context, speed))
            }
        }
    }

/** Where it comes from, or where it goes. */
internal fun Transfer.way(context: Context): String {
    val name = device.ifEmpty { context.getString(R.string.device_without_name) }
    return context.getString(if (isSent) R.string.sent_to else R.string.received_from, name)
}

private fun size(
    context: Context,
    bytes: ULong,
) = Formatter.formatShortFileSize(context, bytes.toLong())
