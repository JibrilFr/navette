package io.github.jibrilfr.navette

import android.app.Application
import android.net.ConnectivityManager
import android.net.Network
import android.os.SystemClock
import android.util.Log
import io.github.jibrilfr.navette.core.AndroidPlatform
import io.github.jibrilfr.navette.core.Exchange
import io.github.jibrilfr.navette.core.ExchangeContent
import io.github.jibrilfr.navette.core.Failure
import io.github.jibrilfr.navette.core.IncomingFile
import io.github.jibrilfr.navette.core.LinkState
import io.github.jibrilfr.navette.core.Navette
import io.github.jibrilfr.navette.core.State
import io.github.jibrilfr.navette.platform.Clipboard
import io.github.jibrilfr.navette.platform.KeystoreStorage
import io.github.jibrilfr.navette.platform.Notifications
import io.github.jibrilfr.navette.platform.ReceivedFiles
import io.github.jibrilfr.navette.platform.SendTile
import io.github.jibrilfr.navette.platform.ShareTargets
import io.github.jibrilfr.navette.platform.SyncService
import io.github.jibrilfr.navette.platform.TestRelay
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File

/** What the screens know. */
data class Shown(
    /** The network, once it was read. */
    val state: State? = null,
    val history: List<Exchange> = emptyList(),
    /** The protected storage does not work: nothing can be done. */
    val isBroken: Boolean = false,
)

/** Runs the core, and gives it what it needs from Android. */
class Session(
    private val app: Application,
) {
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val core = CompletableDeferred<Navette>()
    private val mutableShown = MutableStateFlow(Shown())
    private val changes = Channel<Unit>(Channel.CONFLATED)

    val shown: StateFlow<Shown> = mutableShown.asStateFlow()

    val isConnected: Boolean
        get() =
            shown.value.state
                ?.network
                ?.link == LinkState.Connected

    fun start() {
        scope.launch(Dispatchers.IO) {
            val directory = File(app.noBackupFilesDir, "navette").path
            try {
                core.complete(Navette.open(directory, KeystoreStorage(app), Platform(), TestRelay.certificate(app)))
                changes.send(Unit)
            } catch (failure: Failure) {
                Log.e(TAG, "cannot open: ${failure::class.simpleName}")
                mutableShown.value = Shown(isBroken = true)
            }
        }
        scope.launch(Dispatchers.IO) {
            val core = core.await()
            for (change in changes) refresh(core)
        }
        watchNetwork()
    }

    /** Asks something to the core. [Failure] says why it did not work. */
    suspend fun <T> ask(action: (Navette) -> T): T = withContext(Dispatchers.IO) { action(core.await()) }

    /** Checks the connection: the person is looking, or the phone has another network. */
    fun checkConnection() {
        scope.launch { ask(Navette::checkConnection) }
    }

    fun closePairing() {
        scope.launch { ask(Navette::closePairing) }
    }

    private fun refresh(core: Navette) {
        val before = mutableShown.value.state?.network
        val state = core.state()
        mutableShown.value = Shown(state, core.history())
        val network = state.network
        if (network == before) return
        SyncService.update(app, network)
        SendTile.refresh(app)
        if (network?.devices != before?.devices) ShareTargets.update(app, network?.devices.orEmpty())
    }

    private fun watchNetwork() {
        val callback =
            object : ConnectivityManager.NetworkCallback() {
                override fun onAvailable(network: Network) = checkConnection()

                override fun onLost(network: Network) = checkConnection()
            }
        app.getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(callback)
    }

    private inner class Platform : AndroidPlatform {
        override fun wallClock(): ULong = System.currentTimeMillis().toULong()

        override fun steadyClock(): ULong = SystemClock.elapsedRealtime().toULong()

        override fun changed() {
            changes.trySend(Unit)
        }

        override fun clipboard(
            device: String,
            content: ExchangeContent,
            oneTime: Boolean,
            sensitive: Boolean,
        ) {
            scope.launch {
                if (!Clipboard.put(app, content, oneTime, sensitive)) Notifications.copyFailed(app)
            }
        }

        override fun file(file: IncomingFile) {
            scope.launch(Dispatchers.IO) {
                val saved = ReceivedFiles.save(app, file)
                if (saved == null) {
                    // It stays in the core, and is given again at the next start.
                    Notifications.fileNotSaved(app, file)
                } else {
                    ask { it.fileSaved(file.id, saved.toString()) }
                    Notifications.fileReceived(app, file, saved)
                }
            }
        }

        override fun notDelivered() = Notifications.notDelivered(app)
    }

    private companion object {
        const val TAG = "Navette"
    }
}
