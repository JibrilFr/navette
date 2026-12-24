package io.github.jibrilfr.navette.phone

import android.app.Application
import android.util.Log
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.DeviceKind
import io.github.jibrilfr.navette.core.Failure
import io.github.jibrilfr.navette.core.Message
import io.github.jibrilfr.navette.core.Ringing
import io.github.jibrilfr.navette.devices
import io.github.jibrilfr.navette.nameOf
import io.github.jibrilfr.navette.platform.Photos
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

/** What this phone does with the computers of the person, besides the clipboard and the files. */
class PhoneLink(
    private val app: Application,
    private val session: Session,
) {
    val store = PhoneChoicesStore(app)
    private val calls = Calls(app) { tell(Message.Call(it)) }
    private val incoming = Channel<FromDevice>(WAITING)
    private val ringer = Ringer(app, session.scope)
    private val outgoing = Channel<ToDevice>(WAITING)

    fun start() {
        session.scope.launch {
            // One at a time: the end of a call must not overtake its start.
            for ((device, message) in outgoing) {
                try {
                    session.ask { if (device == null) it.tellComputers(message) else it.sendMessage(message, device) }
                } catch (_: Failure) {
                    // It only makes sense now: there is nothing to try again.
                }
            }
        }
        session.scope.launch {
            for ((device, message) in incoming) follow(device, message)
        }
        session.scope.launch {
            store.choices.collect {
                calls.listen(it.tellsCalls)
                PhoneNotifications.forgetUnwanted()
            }
        }
        session.scope.launch { greetComputers() }
        ringer.recover()
    }

    /** A computer that was away may have missed the end of a call. */
    private suspend fun greetComputers() {
        var before = emptySet<String>()
        session.shown
            .map { computers().filter(Device::isConnected).map(Device::id).toSet() }
            .distinctUntilChanged()
            .collect {
                for (device in it - before) {
                    if (store.choices.value.tellsCalls) outgoing.trySend(ToDevice(device, Message.Call(calls.isActive)))
                }
                before = it
            }
    }

    private fun computers(): List<Device> =
        session.devices().filter {
            !it.isThis && it.kind != DeviceKind.PHONE && it.kind != DeviceKind.TABLET
        }

    /** The person looks at the app, and may have just given or taken back a permission. */
    fun resume() {
        calls.listen(store.choices.value.tellsCalls)
        ringer.recover()
    }

    /** Tells something to the connected computers. */
    fun tell(message: Message) {
        outgoing.trySend(ToDevice(null, message))
    }

    /** Does what a computer asks, if the person allowed it. It returns at once: the core calls it. */
    fun receive(
        device: String,
        message: Message,
    ) {
        incoming.trySend(FromDevice(device, message))
    }

    @Suppress("TooGenericExceptionCaught") // Android can refuse in many ways, and the next message must still be used.
    private fun follow(
        device: String,
        message: Message,
    ) {
        // Phones do nothing with what other phones say.
        if (computers().none { it.id == device }) return
        try {
            when (message) {
                is Message.Ring -> ring(device, message.isOn)
                is Message.Reply -> reply(device, message)
                is Message.MuteApp -> mute(message.app)
                Message.AskPhoto -> Photos.asked(app, device, session.nameOf(device))
                else -> Unit
            }
        } catch (problem: RuntimeException) {
            Log.w("Navette", "message not used: ${problem::class.simpleName}")
        }
    }

    private fun reply(
        device: String,
        message: Message.Reply,
    ) {
        val isSent = PhoneNotifications.reply(message.key, message.text)
        if (!isSent) outgoing.trySend(ToDevice(device, Message.ReplyFailed(message.key)))
    }

    private fun mute(app: String) {
        if (store.choices.value.shares(app)) store.change { it.copy(apps = it.apps + (app to false)) }
    }

    private fun ring(
        device: String,
        isOn: Boolean,
    ) {
        val answer = { ringing: Ringing ->
            outgoing.trySend(ToDevice(device, Message.Ringing(ringing)))
            Unit
        }
        if (isOn) ringer.start(device, store.choices.value.canRing, answer) else ringer.stop()
    }

    /** The person found the phone. */
    fun stopRinging() = ringer.stop()

    /** Without a device, it is for every computer. */
    private data class ToDevice(
        val device: String?,
        val message: Message,
    )

    private data class FromDevice(
        val device: String,
        val message: Message,
    )

    private companion object {
        /** More messages than this at once are lost. */
        const val WAITING = 64
    }
}
