package io.github.jibrilfr.navette

import io.github.jibrilfr.navette.core.DeviceKind
import io.github.jibrilfr.navette.core.Language
import io.github.jibrilfr.navette.core.installRelay
import io.github.jibrilfr.navette.platform.KeystoreStorage
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch

/** The creation of a network. */
sealed interface Creation {
    data object None : Creation

    /** [isWithKey] when Navette puts the relay on Cloudflare itself. */
    data class Running(
        val isWithKey: Boolean,
    ) : Creation

    /** The words, until the person says that they are kept. */
    data class Words(
        val relay: String,
        val words: String,
        /** A key of Cloudflare was used: the person should delete it. */
        val isKeyLeft: Boolean = false,
    ) : Creation {
        internal fun encoded() = listOfNotNull(relay, words, KEY.takeIf { isKeyLeft }).joinToString("\n")

        internal companion object {
            private const val KEY = "key"

            fun decoded(text: String): Words? {
                val lines = text.split('\n')
                return if (lines.size < 2) null else Words(lines[0], lines[1], KEY in lines.drop(2))
            }
        }
    }
}

/** A relay that was put on Cloudflare, and that serves no network yet. */
data class InstalledRelay(
    val address: String,
    val setupCode: String,
) {
    internal fun encoded() = "$address\n$setupCode"

    internal companion object {
        fun decoded(text: String): InstalledRelay? {
            val lines = text.split('\n')
            return if (lines.size == 2) InstalledRelay(lines[0], lines[1]) else null
        }
    }
}

/** Creates a network. It goes on if the screen is turned or left, because its words are only given once. */
class Creator(
    private val session: Session,
    private val storage: KeystoreStorage,
) {
    private val mutableState = MutableStateFlow<Creation>(Creation.None)
    val state: StateFlow<Creation> = mutableState.asStateFlow()
    private val mutableInstalled = MutableStateFlow<InstalledRelay?>(null)

    /** Only this device still has to connect to it: a second relay must not be installed. */
    val installed: StateFlow<InstalledRelay?> = mutableInstalled.asStateFlow()

    /** Uses a relay that the person deployed. The words then wait in [state]. */
    suspend fun create(
        relay: String,
        code: String,
        name: String,
        kind: DeviceKind,
        language: Language,
    ) = run(isWithKey = false) {
        val words = session.ask { it.create(relay, code, name, kind, language) }
        Creation.Words(relay, words)
    }

    /** Puts a relay on the Cloudflare account of this [key], unless it was already done. The key is not kept. */
    suspend fun install(
        key: String,
        name: String,
        kind: DeviceKind,
        language: Language,
    ) = run(isWithKey = true) {
        val relay = installed.value ?: newRelay(key)
        val words = session.ask { it.create(relay.address, relay.setupCode, name, kind, language) }
        Creation.Words(relay.address, words, isKeyLeft = true)
    }

    private fun newRelay(key: String): InstalledRelay {
        val code = newSetupCode()
        val relay = InstalledRelay(installRelay(key, code), code)
        mutableInstalled.value = relay
        // The connection may be lost now, or the app stopped.
        runCatching { storage.write(INSTALLED, relay.encoded().encodeToByteArray()) }
        return relay
    }

    /** The person wants another relay. */
    fun forgetInstalled() {
        mutableInstalled.value = null
        session.scope.launch(Dispatchers.IO) { storage.erase(INSTALLED) }
    }

    private suspend fun run(
        isWithKey: Boolean,
        action: suspend () -> Creation.Words,
    ) {
        val running = Creation.Running(isWithKey)
        if (!mutableState.compareAndSet(Creation.None, running)) return
        val task =
            session.scope.async(Dispatchers.IO) {
                try {
                    val words = action()
                    // They would be lost for good if the app was stopped before the person keeps them.
                    runCatching { storage.write(WORDS, words.encoded().encodeToByteArray()) }
                    mutableState.value = words
                    if (isWithKey) forgetInstalled()
                } finally {
                    mutableState.compareAndSet(running, Creation.None)
                }
            }
        task.await()
    }

    /** Finds again what was not finished, if the app was stopped. */
    fun restore() {
        mutableInstalled.value = storage.read(INSTALLED)?.decodeToString()?.let(InstalledRelay::decoded)
        mutableState.value = storage.read(WORDS)?.decodeToString()?.let(Creation.Words::decoded) ?: return
    }

    /** The person kept the words. */
    fun wordsKept() {
        mutableState.value = Creation.None
        session.scope.launch(Dispatchers.IO) { storage.erase(WORDS) }
    }

    private companion object {
        const val WORDS = "words-to-keep"
        const val INSTALLED = "relay-to-connect"
    }
}
