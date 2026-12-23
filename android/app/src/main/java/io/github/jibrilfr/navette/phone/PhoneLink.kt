package io.github.jibrilfr.navette.phone

import android.app.Application
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.core.Failure
import io.github.jibrilfr.navette.core.Message
import io.github.jibrilfr.navette.core.Ringing
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch

/** What this phone does with the computers of the person, besides the clipboard and the files. */
class PhoneLink(
    private val app: Application,
    private val session: Session,
) {
    val store = PhoneChoicesStore(app)
    private val calls = Calls(app) { tell(Message.Call(it)) }
    private val ringer = Ringer(app, session.scope)
    private val outgoing = Channel<Message>(WAITING)

    fun start() {
        session.scope.launch {
            // One at a time: the end of a call must not overtake its start.
            for (message in outgoing) {
                try {
                    session.ask { it.tellComputers(message) }
                } catch (_: Failure) {
                    // It only makes sense now: there is nothing to try again.
                }
            }
        }
        session.scope.launch {
            store.choices.collect { calls.listen(it.tellsCalls) }
        }
    }

    /** The person may have just given or taken back a permission. */
    fun resume() = calls.listen(store.choices.value.tellsCalls)

    /** Tells something to the connected computers. */
    fun tell(message: Message) {
        outgoing.trySend(message)
    }

    /** Does what a computer asks, if the person allowed it. */
    fun receive(
        device: String,
        message: Message,
    ) {
        when (message) {
            is Message.Ring -> ring(device, message.isOn)

            is Message.Reply -> PhoneNotifications.reply(message.key, message.text)

            is Message.MuteApp -> store.change { it.copy(apps = it.apps + (message.app to false)) }

            // Phones do nothing with what other phones say.
            else -> Unit
        }
    }

    private fun ring(
        device: String,
        isOn: Boolean,
    ) {
        val answer = { ringing: Ringing ->
            session.scope.launch {
                try {
                    session.ask { it.sendMessage(Message.Ringing(ringing), device) }
                } catch (_: Failure) {
                    // The computer left.
                }
            }
            Unit
        }
        if (isOn) ringer.start(store.choices.value.canRing, answer) else ringer.stop()
    }

    /** The person found the phone. */
    fun stopRinging() = ringer.stop()

    private companion object {
        /** More messages than this at once are lost. */
        const val WAITING = 64
    }
}
