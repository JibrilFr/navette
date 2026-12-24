package io.github.jibrilfr.navette

import android.app.Application
import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.os.SystemClock
import android.util.Log
import io.github.jibrilfr.navette.core.AndroidPlatform
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.Exchange
import io.github.jibrilfr.navette.core.ExchangeContent
import io.github.jibrilfr.navette.core.Failure
import io.github.jibrilfr.navette.core.IncomingFile
import io.github.jibrilfr.navette.core.LinkState
import io.github.jibrilfr.navette.core.Message
import io.github.jibrilfr.navette.core.Navette
import io.github.jibrilfr.navette.core.State
import io.github.jibrilfr.navette.phone.PhoneLink
import io.github.jibrilfr.navette.platform.ApkInstaller
import io.github.jibrilfr.navette.platform.Clipboard
import io.github.jibrilfr.navette.platform.FileNotifications
import io.github.jibrilfr.navette.platform.KeystoreStorage
import io.github.jibrilfr.navette.platform.Links
import io.github.jibrilfr.navette.platform.LocalNetwork
import io.github.jibrilfr.navette.platform.Outbox
import io.github.jibrilfr.navette.platform.PastedImages
import io.github.jibrilfr.navette.platform.Photos
import io.github.jibrilfr.navette.platform.ProblemNotifications
import io.github.jibrilfr.navette.platform.ReceivedFiles
import io.github.jibrilfr.navette.platform.SendTile
import io.github.jibrilfr.navette.platform.ShareTargets
import io.github.jibrilfr.navette.platform.SyncService
import io.github.jibrilfr.navette.platform.TestRelay
import io.github.jibrilfr.navette.platform.TransferNotifications
import io.github.jibrilfr.navette.platform.Transfers
import io.github.jibrilfr.navette.platform.awake
import io.github.jibrilfr.navette.updates.AppUpdates
import io.github.jibrilfr.navette.updates.GitHubSource
import io.github.jibrilfr.navette.updates.PreferencesMemory
import io.github.jibrilfr.navette.updates.TestSource
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineExceptionHandler
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import kotlin.time.Duration.Companion.hours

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
    private val handler =
        CoroutineExceptionHandler { _, problem ->
            // Nothing that runs here may stop the app: it would start again, and fail again.
            Log.e(TAG, "not done: ${problem::class.simpleName}")
        }
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default + handler)
    private val storage = KeystoreStorage(app)
    private val core = CompletableDeferred<Navette>()
    private val mutableShown = MutableStateFlow(Shown())
    private val changes = Channel<Unit>(Channel.CONFLATED)

    private val copies = Channel<Incoming>(Channel.UNLIMITED)

    val shown: StateFlow<Shown> = mutableShown.asStateFlow()

    private val mutableTurns = MutableStateFlow(0)

    /** Moves each time the core has something new, even what [shown] does not list. */
    val turns: StateFlow<Int> = mutableTurns.asStateFlow()

    /** The code that another app scanned, until the person used it or left the screen. */
    val scanned = MutableStateFlow<String?>(null)
    val creator = Creator(this, storage)
    val phone = PhoneLink(app, this)
    val outbox = Outbox(app, this)
    val transfers = Transfers(this)
    val relayCare = RelayCare(app, scope)
    val installer = ApkInstaller(app)
    val updates =
        AppUpdates(
            scope,
            TestSource.find(app) ?: GitHubSource,
            PreferencesMemory(app, BuildConfig.VERSION_NAME),
            installer,
        )

    val isConnected: Boolean
        get() {
            val network = shown.value.state?.network ?: return false
            return network.link == LinkState.Connected || network.devices.any { it.isConnected && !it.isThis }
        }

    fun start() {
        outbox.tellInterrupted()
        scope.launch(Dispatchers.IO) { open() }
        // One at a time, in the order they arrived: the last one must stay on the clipboard.
        scope.launch {
            for (copy in copies) {
                if (!Clipboard.put(app, copy.content, copy.isOneTime, copy.isSensitive)) {
                    ProblemNotifications
                        .copyFailed(app)
                }
                if (copy.isOneTime) scope.launch { Clipboard.eraseOneTime(app) }
            }
        }
        scope.launch { Clipboard.eraseOneTime(app) }
        scope.launch(Dispatchers.IO) {
            val core = core.await()
            for (change in changes) attempt { refresh(core) }
        }
        scope.launch {
            LocalNetwork
                .listenWhile(
                    app,
                    shown.map {
                        it.state
                            ?.network
                            ?.devices
                            .orEmpty()
                            .any { device -> !device.isConnected && !device.isThis }
                    },
                )
        }
        scope.launch { transfers.follow() }
        scope.launch { TransferNotifications(app, transfers.shown).follow() }
        watchNetwork()
        phone.start()
        scope.launch {
            // This does not wake the phone up: it comes with what does.
            while (true) {
                delay(1.hours)
                updates.search.passing()
            }
        }
    }

    /** The person looks at the app: what could not be done in the background can be done now. */
    fun resume() {
        val current = shown.value
        if (current.isBroken) scope.launch(Dispatchers.IO) { open() }
        current.state?.network?.let { SyncService.update(app, it) }
        phone.resume()
        // The local network can also be allowed in the settings of Android, while no screen is there to notice it.
        scope.launch { ask { it.useLocalNetwork(LocalNetwork.isAllowed(app)) } }
        checkConnection()
        updates.opened()
    }

    /** Forgets everything, when the storage of this device cannot be read anymore. */
    suspend fun startAgain() =
        withContext(Dispatchers.IO) {
            if (core.isCompleted) return@withContext
            storage.eraseAll()
            directory().deleteRecursively()
            forgetOutside(app)
            open()
        }

    /** Forgets the network, its keys and what was exchanged. */
    suspend fun leave() {
        ask(Navette::leave)
        forgetOutside(app)
    }

    /** Asks something to the core. [Failure] says why it did not work. */
    suspend fun <T> ask(action: (Navette) -> T): T =
        withContext(Dispatchers.IO) {
            if (shown.first { it.state != null || it.isBroken }.isBroken) throw Failure.Storage()
            action(core.await())
        }

    private fun directory() = File(app.noBackupFilesDir, "navette")

    @Synchronized
    private fun open() {
        if (core.isCompleted) return
        try {
            val opened = Navette.open(directory().path, storage, Platform(), TestRelay.certificate(app))
            creator.restore()
            opened.useLocalNetwork(LocalNetwork.isAllowed(app))
            core.complete(opened)
            changes.trySend(Unit)
        } catch (failure: Failure) {
            Log.e(TAG, "cannot open: ${failure::class.simpleName}")
            mutableShown.value = Shown(isBroken = true)
        }
    }

    /** Checks the connection: the person is looking, or the phone has another network. */
    fun checkConnection() {
        scope.launch { LocalNetwork.listen(app) }
        scope.launch { ask(Navette::checkConnection) }
    }

    /** The person may have just allowed the local network. */
    fun useLocalNetwork() {
        scope.launch { LocalNetwork.listen(app) }
        scope.launch {
            ask { it.useLocalNetwork(LocalNetwork.isAllowed(app)) }
        }
    }

    private fun refresh(core: Navette) {
        val before = mutableShown.value.state?.network
        val state = core.state()
        mutableShown.value = Shown(state, core.history())
        mutableTurns.update { it + 1 }
        val network = state.network
        if (network == before) return
        attempt { SyncService.update(app, network) }
        attempt { SendTile.refresh(app) }
        val devices = network?.devices.orEmpty()
        if (devices.map(::target) == before?.devices.orEmpty().map(::target)) return
        attempt { ShareTargets.update(app, devices) }
    }

    private fun watchNetwork() {
        val callback =
            object : ConnectivityManager.NetworkCallback() {
                override fun onAvailable(network: Network) {
                    checkConnection()
                    updates.search.passing()
                }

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
            copies.trySend(Incoming(content, oneTime, sensitive))
        }

        override fun message(
            deviceId: String,
            message: Message,
        ) {
            if (message is Message.Link) {
                scope.launch { Links.received(app, nameOf(deviceId), message.url, message.isShared) }
            } else {
                phone.receive(deviceId, message)
            }
        }

        override fun file(file: IncomingFile) {
            scope.launch(Dispatchers.IO) {
                // The core has the whole file: nothing else keeps the phone awake anymore.
                val saved = awake(app) { ReceivedFiles.save(app, file) }
                if (saved == null) {
                    // It stays in the core, and is given again at the next start.
                    ProblemNotifications.fileNotSaved(app, file)
                } else {
                    ask { it.fileSaved(file.id, saved.toString()) }
                    FileNotifications.received(app, scope, file, saved)
                }
            }
        }

        override fun notDelivered(exchange: Exchange?) = ProblemNotifications.notDelivered(app, exchange)
    }

    /** A copy that waits for its turn. */
    private class Incoming(
        val content: ExchangeContent,
        val isOneTime: Boolean,
        val isSensitive: Boolean,
    )

    private companion object {
        const val TAG = "Navette"
    }
}

/** The devices of the network, this one too. */
fun Session.devices(): List<Device> =
    shown.value.state
        ?.network
        ?.devices
        .orEmpty()

fun Session.nameOf(device: String) = devices().find { it.id == device }?.name.orEmpty()

fun Session.closePairing() {
    scope.launch { ask(Navette::closePairing) }
}

/** What Android refuses at times must not stop the rest: the screens would not be told anything anymore. */
internal fun attempt(action: () -> Unit) {
    runCatching(action).onFailure { Log.e("Navette", "refused: ${it::class.simpleName}") }
}

/** What is kept outside of the core: files that other apps read or write, and what was said of the exchanges. */
internal fun forgetOutside(context: Context) {
    ProblemNotifications.forgetNotDelivered(context)
    PastedImages.forget(context)
    Photos.forget(context)
}

/** What the share menu shows of a device. Android limits how often it changes. */
private fun target(device: Device) = Triple(device.id, device.name, device.kind)
