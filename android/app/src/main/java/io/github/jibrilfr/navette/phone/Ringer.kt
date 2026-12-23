package io.github.jibrilfr.navette.phone

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.media.AudioManager
import android.util.Log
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
    private var end: Job? = null
    private var volume: Int? = null
    private var answer: (Ringing) -> Unit = {}

    @Synchronized
    fun start(
        isAllowed: Boolean,
        onChange: (Ringing) -> Unit,
    ) {
        stop()
        if (!isAllowed || !RingingNotification.isAllowed(context)) {
            onChange(Ringing.NOT_ALLOWED)
            return
        }
        answer = onChange
        volume = setVolume(audio.getStreamMaxVolume(AudioManager.STREAM_ALARM))
        RingingNotification.show(context)
        onChange(Ringing.STARTED)
        end =
            scope.launch {
                delay(LONGEST)
                stop()
            }
    }

    @Synchronized
    fun stop() {
        val running = end ?: return
        end = null
        RingingNotification.hide(context)
        volume?.let(::setVolume)
        volume = null
        answer(Ringing.STOPPED)
        running.cancel()
    }

    /** Returns the volume before. */
    private fun setVolume(volume: Int): Int? =
        try {
            val before = audio.getStreamVolume(AudioManager.STREAM_ALARM)
            audio.setStreamVolume(AudioManager.STREAM_ALARM, volume, 0)
            before
        } catch (problem: SecurityException) {
            // “Do not disturb” protects it: it rings with the volume of the person.
            Log.w("Navette", "volume not changed: ${problem::class.simpleName}")
            null
        }

    private companion object {
        val LONGEST = 1.minutes
    }
}

/** The person touched “Stop”, or removed the notification. */
class StopRinging : BroadcastReceiver() {
    override fun onReceive(
        context: Context,
        intent: Intent,
    ) = (context.applicationContext as NavetteApp).session.phone.stopRinging()
}
