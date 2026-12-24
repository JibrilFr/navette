package io.github.jibrilfr.navette.platform

import android.content.Context
import android.os.PowerManager

/** Keeps the phone awake during the [action], but not without end: a file of another app can stay stuck. */
internal inline fun <T> awake(
    context: Context,
    action: () -> T,
): T {
    val lock = wakeLock(context)
    lock.acquire(LONGEST)
    return try {
        action()
    } finally {
        lock.release()
    }
}

/** It can be released even if Android already took it back. */
internal fun wakeLock(context: Context): PowerManager.WakeLock =
    context
        .getSystemService(PowerManager::class.java)
        .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "navette:transfer")
        .apply { setReferenceCounted(false) }

/** In milliseconds. Something that takes longer without moving is stuck. */
internal const val LONGEST = 10 * 60 * 1000L
