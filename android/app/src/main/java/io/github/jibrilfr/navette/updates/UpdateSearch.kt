package io.github.jibrilfr.navette.updates

import io.github.jibrilfr.navette.core.Failure
import io.github.jibrilfr.navette.isDue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlin.time.Duration
import kotlin.time.Duration.Companion.days
import kotlin.time.Duration.Companion.hours

/** Looks for a new version, from time to time or when the person asks. */
class UpdateSearch internal constructor(
    private val scope: CoroutineScope,
    private val source: UpdateSource,
    private val state: UpdateState,
    private val device: UpdateDevice,
    private val now: () -> Long,
) {
    private val checking = Mutex()

    internal fun opened() = look(EACH_OPENING)

    /** The app runs, and nobody may be looking at it. */
    fun passing() = look(EACH_DAY)

    private fun look(every: Duration) {
        val isWanted = source.isAutomatic && state.now.isAutomatic && !checking.isLocked
        if (!isWanted || !isDue(state.remembered.checkedAt, now(), every)) return
        scope.launch(Dispatchers.IO) {
            try {
                check()
            } catch (_: Failure) {
                // Without a connection, it is for another time.
            }
        }
    }

    /** The person asks for it: they get an answer. */
    fun checkNow(): Job {
        state.change { it.copy(check = Check.Running) }
        return scope.launch(Dispatchers.IO) {
            val answer =
                try {
                    check()
                    if (state.now.found == null) Check.UpToDate else Check.None
                } catch (failure: Failure) {
                    Check.Failed(failure)
                }
            state.change { it.copy(check = answer) }
        }
    }

    private suspend fun check() =
        checking.withLock {
            if (state.now.step.isBusy) return@withLock
            val found = source.check()
            state.remember { it.copy(checkedAt = now(), found = found, isClosed = false) }
            // The person may have started to install the one before meanwhile.
            state.change { if (it.step.isBusy) it else it.copy(found = found, isClosed = false) }
            if (found != null && state.remembered.told != found.version) {
                if (!device.isVisible()) device.notices.found(found.version)
                state.remember { it.copy(told = found.version) }
            }
        }

    fun setAutomatic(isOn: Boolean) {
        state.remember { it.copy(isAutomatic = isOn) }
        state.change { it.copy(isAutomatic = isOn) }
        if (isOn) opened()
    }

    private companion object {
        val EACH_OPENING = 4.hours
        val EACH_DAY = 1.days
    }
}
