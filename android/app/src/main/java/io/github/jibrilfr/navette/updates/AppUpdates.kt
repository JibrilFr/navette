package io.github.jibrilfr.navette.updates

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.StateFlow

/** Finds the new versions of Navette, and installs them when the person wants it. */
class AppUpdates(
    scope: CoroutineScope,
    source: UpdateSource,
    memory: UpdateMemory,
    private val device: UpdateDevice,
    now: () -> Long = System::currentTimeMillis,
) {
    private val state = UpdateState(memory)
    val updates: StateFlow<Updates> = state.updates
    val search = UpdateSearch(scope, source, state, device, now)
    val installation = UpdateInstallation(scope, source, state, device, now)

    /** The person opens the app, or comes back to it. */
    fun opened() {
        installation.comeBack()
        device.notices.hide()
        search.opened()
    }

    fun close() {
        state.remember { it.copy(isClosed = true) }
        state.change { it.copy(isClosed = true, step = Step.Ready) }
    }
}
