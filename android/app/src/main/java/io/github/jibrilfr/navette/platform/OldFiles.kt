package io.github.jibrilfr.navette.platform

import java.io.File

/**
 * Erases what is in this folder for more than an hour. Android may start the app again just after it stopped it: what
 * is recent is still needed, to paste an image or to send a photo. Android also empties the clipboard after an hour.
 */
internal fun File.eraseOldFiles(now: Long = System.currentTimeMillis()) {
    // The clock may have been set back since: what seems to come from later is old too.
    listFiles().orEmpty().filter { now - it.lastModified() !in 0..RECENT }.forEach(File::delete)
}

/** In milliseconds. */
private const val RECENT = 60 * 60 * 1000L
