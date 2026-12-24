package io.github.jibrilfr.navette.updates

import io.github.jibrilfr.navette.core.Failure
import io.github.jibrilfr.navette.core.Update
import io.github.jibrilfr.navette.isDue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.io.IOException
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds

/** Downloads the version that was found, then gives it to Android. */
class UpdateInstallation internal constructor(
    private val scope: CoroutineScope,
    private val source: UpdateSource,
    private val state: UpdateState,
    private val device: UpdateDevice,
    private val now: () -> Long,
) {
    @Volatile private var isStopped = false

    fun start() {
        val update = state.now.found
        if (update == null || state.now.step.isBusy) return
        if (!device.canInstall()) {
            state.show(Step.NeedsRight)
            return
        }
        isStopped = false
        state.show(Step.Downloading(0))
        scope.launch(Dispatchers.IO) { downloadAndInstall(update)?.let(state::show) }
    }

    /** Returns why it stopped. It is null once Android has the file: its answer may already be there. */
    private fun downloadAndInstall(update: Update): Step? =
        try {
            source.download(update, device.path) { done ->
                if (!isStopped) state.show(Step.Downloading(percent(done, update.length)))
                !isStopped
            }
            state.show(Step.Installing)
            // This process ends as soon as Android has replaced the app.
            state.remember { it.copy(installing = update.version) }
            device.install()
            null
        } catch (_: Failure.Cancelled) {
            Step.Ready
        } catch (failure: Failure) {
            Step.Failed(failure)
        } catch (_: IOException) {
            Step.Failed(null)
        } catch (_: SecurityException) {
            Step.Failed(null)
        } finally {
            device.erase()
        }

    fun cancel() {
        isStopped = true
    }

    /** The person wants to allow Navette to install. It goes on when they come back. */
    fun allow() {
        state.remember { it.copy(leftAt = now()) }
        device.askToInstall()
    }

    internal fun comeBack() {
        val leftAt = state.remembered.leftAt
        if (leftAt != 0L) {
            // Android may have stopped the app when the person allowed it.
            state.remember { it.copy(leftAt = 0) }
            if (!isDue(leftAt, now(), LONGEST_VISIT) && device.canInstall()) start()
        }
        if (state.now.step == Step.Installing) askAgain()
    }

    /** The person may have left the question of Android without an answer. If they did answer, this comes at once. */
    private fun askAgain() {
        scope.launch {
            delay(ANSWER)
            if (state.now.step == Step.Installing && device.isVisible()) device.showQuestion()
        }
    }

    /** Android did not install it. */
    fun refused(isByPerson: Boolean) {
        state.remember { it.copy(installing = null) }
        state.show(if (isByPerson) Step.Ready else Step.Failed(null))
    }

    /** Android has just replaced the app by this version. */
    fun replaced() {
        val isOwn = state.remembered.installing == device.version
        state.remember { it.copy(installing = null) }
        // Some versions of Android open the app again by themselves.
        if (isOwn && !device.isVisible()) device.notices.installed(device.version)
    }

    private companion object {
        val LONGEST_VISIT = 10.minutes
        val ANSWER = 1.seconds
    }
}
