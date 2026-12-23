package io.github.jibrilfr.navette.phone

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.media.AudioManager
import android.util.Log
import androidx.core.content.edit
import io.github.jibrilfr.navette.NavetteApp
import io.github.jibrilfr.navette.core.Ringing
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.time.Duration.Companion.minutes

/**
 * Makes the phone ring so that the person finds it. The sound is that of a notification which repeats, on the volume of
 * the alarms: Android plays it even when the app is closed and the phone is silent.
 */
class Ringer(
    private val context: Context,
    private val scope: CoroutineScope,
) {
    private val audio = context.getSystemService(AudioManager::class.java)
    private val loudest = audio.getStreamMaxVolume(AudioManager.STREAM_ALARM)
    private var end: Job? = null
    private val answers = mutableMapOf<String, (Ringing) -> Unit>()

    /** Kept on the disk: Android can close the app while it rings. */
    private val stored = context.getSharedPreferences("ringer", Context.MODE_PRIVATE)

    /** Stops what the last time left, if the app was closed while it rang. */
    @Synchronized
    fun recover() {
        if (end == null) silence()
    }

    @Synchronized
    fun start(
        device: String,
        isAllowed: Boolean,
        onChange: (Ringing) -> Unit,
    ) {
        if (!isAllowed || !RingingNotification.isAllowed(context)) {
            onChange(Ringing.NOT_ALLOWED)
            return
        }
        answers[device] = onChange
        onChange(Ringing.STARTED)
        if (end != null) return
        // If the last time could not be undone, the volume to give back is still the one before it.
        if (!stored.contains(VOLUME) || !isLoudest()) {
            stored.edit(commit = true) { putInt(VOLUME, audio.getStreamVolume(AudioManager.STREAM_ALARM)) }
        }
        setVolume(loudest)
        RingingNotification.show(context)
        end =
            scope.launch {
                delay(LONGEST)
                stop()
            }
    }

    @Synchronized
    fun stop() {
        silence()
        val running = end ?: return
        end = null
        answers.values.forEach { it(Ringing.STOPPED) }
        answers.clear()
        running.cancel()
    }

    private fun silence() {
        RingingNotification.hide(context)
        if (!stored.contains(VOLUME)) return
        val before = stored.getInt(VOLUME, 0)
        // If it is not the loudest anymore, the person changed it.
        if (isLoudest()) setVolume(before)
        // Android can ignore the change while nobody looks at the app: it is tried again later.
        if (!isLoudest() || before == loudest) stored.edit { remove(VOLUME) }
    }

    private fun isLoudest() = audio.getStreamVolume(AudioManager.STREAM_ALARM) == loudest

    private fun setVolume(volume: Int) {
        try {
            audio.setStreamVolume(AudioManager.STREAM_ALARM, volume, 0)
        } catch (problem: SecurityException) {
            // “Do not disturb” protects it: it rings with the volume of the person.
            Log.w("Navette", "volume not changed: ${problem::class.simpleName}")
        }
    }

    private companion object {
        val LONGEST = 1.minutes
        const val VOLUME = "volume"
    }
}

/** The person touched “Stop”, or removed the notification. */
class StopRinging : BroadcastReceiver() {
    override fun onReceive(
        context: Context,
        intent: Intent,
    ) = (context.applicationContext as NavetteApp).session.phone.stopRinging()
}
