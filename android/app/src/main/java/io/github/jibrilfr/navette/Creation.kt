package io.github.jibrilfr.navette

import io.github.jibrilfr.navette.core.DeviceKind
import io.github.jibrilfr.navette.core.Language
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

    data object Running : Creation

    /** The words, until the person says that they are kept. */
    data class Words(
        val relay: String,
        val words: String,
    ) : Creation
}

/** Creates a network. It goes on if the screen is turned or left, because its words are only given once. */
class Creator(
    private val session: Session,
    private val storage: KeystoreStorage,
) {
    private val mutableState = MutableStateFlow<Creation>(Creation.None)
    val state: StateFlow<Creation> = mutableState.asStateFlow()

    /** The words then wait in [state]. */
    suspend fun create(
        relay: String,
        code: String,
        name: String,
        kind: DeviceKind,
        language: Language,
    ) {
        mutableState.value = Creation.Running
        val task =
            session.scope.async(Dispatchers.IO) {
                try {
                    val words = session.ask { it.create(relay, code, name, kind, language) }
                    // They would be lost for good if the app was stopped before the person keeps them.
                    runCatching { storage.write(WORDS, "$relay\n$words".encodeToByteArray()) }
                    mutableState.value = Creation.Words(relay, words)
                } finally {
                    mutableState.compareAndSet(Creation.Running, Creation.None)
                }
            }
        task.await()
    }

    /** Finds the words again, if the app was stopped before the person kept them. */
    fun restore() {
        val (relay, words) = storage.read(WORDS)?.decodeToString()?.split('\n') ?: return
        mutableState.value = Creation.Words(relay, words)
    }

    /** The person kept the words. */
    fun wordsKept() {
        mutableState.value = Creation.None
        session.scope.launch(Dispatchers.IO) { storage.erase(WORDS) }
    }

    private companion object {
        const val WORDS = "words-to-keep"
    }
}
