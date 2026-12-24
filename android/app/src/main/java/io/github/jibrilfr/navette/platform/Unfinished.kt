package io.github.jibrilfr.navette.platform

import android.util.Log
import io.github.jibrilfr.navette.R
import java.io.File
import java.io.IOException

/**
 * The files that the person sent, until they leave. If Android stops the app before, the next start says which ones did
 * not leave: nothing else knows them anymore.
 */
internal class Unfinished(
    private val directory: File,
) {
    /** Remembers a file until [forget]. It leaves even if this fails. */
    fun note(
        name: String,
        devices: List<String>,
    ): File? =
        try {
            directory.mkdirs()
            // One by one, so that a file that leaves does not write the others again.
            File.createTempFile("file", null, directory).apply {
                writeText((listOf(name) + devices).joinToString("\n") { it.replace('\n', ' ') })
            }
        } catch (problem: IOException) {
            Log.w("Navette", "file not noted: ${problem::class.simpleName}")
            null
        }

    /** It left, or the person knows that it did not. */
    fun forget(noted: File?) {
        noted?.delete()
    }

    /** What did not leave before the app was stopped. It is only given once, before anything new is noted. */
    fun take(): List<Unsent> {
        val left = directory.listFiles().orEmpty().map(::read)
        directory.deleteRecursively()
        return left.filter { it.size > 1 }.map { Unsent(it.first(), it.drop(1), R.string.file_interrupted) }
    }

    private fun read(noted: File): List<String> =
        try {
            noted.readText().split('\n')
        } catch (problem: IOException) {
            Log.w("Navette", "note not read: ${problem::class.simpleName}")
            emptyList()
        }
}
