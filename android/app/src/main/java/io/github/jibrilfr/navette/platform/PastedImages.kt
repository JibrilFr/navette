package io.github.jibrilfr.navette.platform

import android.content.Context
import android.net.Uri
import android.util.Log
import androidx.core.content.FileProvider
import io.github.jibrilfr.navette.core.ExchangeContent
import java.io.File
import java.io.IOException

/** The images on the clipboard: Android only keeps an address, and the app that pastes reads the file. */
object PastedImages {
    /** They are not encrypted while they can be pasted, so only the last ones stay. */
    fun forget(
        context: Context,
        kept: Int = 0,
    ) {
        directory(context)
            .listFiles()
            .orEmpty()
            .sortedByDescending(File::lastModified)
            .drop(kept)
            .forEach(File::delete)
    }

    /** When the app starts. */
    fun forgetOld(context: Context) = directory(context).eraseOldFiles()

    fun save(
        context: Context,
        image: ExchangeContent.Image,
    ): Uri? =
        try {
            val extension =
                image.mimeType
                    .substringAfter("image/")
                    .filter(Char::isLetterOrDigit)
                    .ifEmpty { "png" }
            val file = File(directory(context), "${System.nanoTime()}.$extension")
            // The one before may still be in the middle of a paste.
            forget(context, kept = 1)
            file.writeBytes(image.bytes)
            FileProvider.getUriForFile(context, "${context.packageName}.files", file)
        } catch (problem: IOException) {
            Log.w("Navette", "image not kept: ${problem::class.simpleName}")
            null
        }

    private fun directory(context: Context) = File(context.cacheDir, "clipboard").apply { mkdirs() }
}
