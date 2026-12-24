package io.github.jibrilfr.navette.platform

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import java.util.concurrent.ConcurrentHashMap

/** The transfers that the person stopped. [cancel] returns false if it could not: the transfer goes on. */
internal class Stopped(
    private val cancel: suspend (transfer: String) -> Boolean,
) {
    private val mutableIds = MutableStateFlow(emptySet<String>())

    /** These are not shown. */
    val ids: StateFlow<Set<String>> = mutableIds.asStateFlow()

    /** What the core calls a file that was copied first. */
    private val names = ConcurrentHashMap<String, String>()

    /** It leaves the screen at once, and comes back if it goes on. */
    suspend fun stop(transfer: String) {
        // First, so that it is not missed if it gets its other name now.
        mutableIds.update { it + transfer }
        val name = names[transfer] ?: transfer
        mutableIds.update { it + name }
        // A copy that just ended cannot be stopped anymore: this is done once the core gives it a name.
        if (!cancel(name) && !Copies.isCopy(name)) mutableIds.update { it - transfer - name }
    }

    /** The copy [before] now has the name [after]. Returns whether the person already stopped it. */
    fun rename(
        before: String,
        after: String,
    ): Boolean {
        names[before] = after
        return before in ids.value
    }
}
