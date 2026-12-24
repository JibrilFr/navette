package io.github.jibrilfr.navette.platform

import io.github.jibrilfr.navette.core.Transfer
import io.github.jibrilfr.navette.core.TransferStage
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import java.io.InputStream
import java.io.OutputStream
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong

/** The person does not want this file to leave anymore. */
class StoppedByPerson : Exception()

/**
 * The files that are copied before they can leave. The core does not know them yet: they are shown like its own
 * transfers, and can be stopped too.
 */
class Copies {
    private val mutableShown = MutableStateFlow(emptyList<Transfer>())
    val shown: StateFlow<List<Transfer>> = mutableShown.asStateFlow()
    private val stopped = ConcurrentHashMap.newKeySet<String>()
    private val last = AtomicLong()

    /**
     * Copies at most [limit] bytes. Only large files are shown. If the other app does not say how large a file is, what
     * was already copied tells.
     */
    fun copy(
        file: OutgoingFiles.Opened,
        device: String,
        from: InputStream,
        to: OutputStream,
        limit: Long,
    ) {
        val id = PREFIX + last.incrementAndGet()
        val length = maxOf(file.length ?: 0, 0)
        var told = 0L
        try {
            from.copyAtMost(to, limit) { done ->
                if (stopped.remove(id)) throw StoppedByPerson()
                if (maxOf(length, done) >= SHOWN_FROM && (told == 0L || done - told >= STEP)) {
                    told = done
                    tell(
                        Transfer(
                            id,
                            true,
                            device,
                            file.name,
                            TransferStage.PREPARING,
                            done.toULong(),
                            length.toULong(),
                            0u,
                        ),
                    )
                }
            }
        } finally {
            stopped.remove(id)
            mutableShown.update { all -> all.filterNot { it.id == id } }
        }
    }

    /** Returns whether it was one of these copies. */
    fun stop(id: String): Boolean {
        val isHere = shown.value.any { it.id == id }
        if (isHere) stopped += id
        return isHere
    }

    private fun tell(copy: Transfer) =
        mutableShown.update { all ->
            if (all.any { it.id == copy.id }) all.map { if (it.id == copy.id) copy else it } else all + copy
        }

    companion object {
        private const val PREFIX = "copy-"

        /** Like the core: anything smaller is gone before it could be read. */
        private const val SHOWN_FROM = 8L * 1024 * 1024
        private const val STEP = 4L * 1024 * 1024

        /** Whether this is the identifier of a copy, and not one of the core. */
        fun isCopy(id: String) = id.startsWith(PREFIX)
    }
}
