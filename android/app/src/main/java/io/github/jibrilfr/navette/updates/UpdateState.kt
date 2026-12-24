package io.github.jibrilfr.navette.updates

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

/** What the person sees, and what is remembered. The search and the installation share it. */
internal class UpdateState(
    private val memory: UpdateMemory,
) {
    private val mutableUpdates =
        MutableStateFlow(memory.remembered.run { Updates(found, isClosed, isAutomatic) })
    val updates: StateFlow<Updates> = mutableUpdates.asStateFlow()
    val now: Updates get() = updates.value
    val remembered: Remembered get() = memory.remembered

    fun change(change: (Updates) -> Updates) = mutableUpdates.update(change)

    fun show(step: Step) = change { it.copy(step = step) }

    @Synchronized
    fun remember(change: (Remembered) -> Remembered) {
        memory.remembered = change(memory.remembered)
    }
}
