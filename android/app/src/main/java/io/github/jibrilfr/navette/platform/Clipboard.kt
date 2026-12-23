package io.github.jibrilfr.navette.platform

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import android.os.PersistableBundle
import android.os.SystemClock
import android.util.Log
import androidx.core.content.FileProvider
import androidx.core.content.edit
import io.github.jibrilfr.navette.core.ExchangeContent
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException

/** What the person can send from the clipboard. */
data class Copied(
    val content: ExchangeContent,
    val isSensitive: Boolean,
)

/** The clipboard of Android. */
object Clipboard {
    /** The name Android itself uses since version 13, which other apps already set before. */
    private const val SENSITIVE = "android.content.extra.IS_SENSITIVE"
    private const val LABEL = "Navette"
    private const val UNTIL = "one-time-until"
    private const val ONE_TIME_LIFE = 120_000L

    /** Puts something on the clipboard. An app can do it in the background, but not read it. */
    suspend fun put(
        context: Context,
        content: ExchangeContent,
        isOneTime: Boolean,
        isSensitive: Boolean,
    ): Boolean {
        val clip = clipOf(context, content) ?: return false
        if (isSensitive || isOneTime) {
            clip.description.extras = PersistableBundle().apply { putBoolean(SENSITIVE, true) }
        }
        val manager = context.getSystemService(ClipboardManager::class.java)
        val isPlaced = withContext(Dispatchers.Main) { runCatching { manager.setPrimaryClip(clip) }.isSuccess }
        if (isPlaced) {
            preferences(context).edit(commit = true) {
                if (isOneTime) putLong(UNTIL, SystemClock.elapsedRealtime() + ONE_TIME_LIFE) else remove(UNTIL)
            }
        }
        return isPlaced
    }

    /**
     * Waits, then erases the last one-time copy, even if the app was stopped meanwhile.
     *
     * Android does not say when something was pasted, nor what another app copied since: that is erased too.
     */
    suspend fun eraseOneTime(context: Context) {
        while (true) {
            val until = preferences(context).getLong(UNTIL, 0)
            if (until == 0L) return
            val left = until - SystemClock.elapsedRealtime()
            // After a restart of the phone, the clipboard is already empty.
            val isOld = left > ONE_TIME_LIFE
            if (left > 0 && !isOld) {
                delay(left)
                continue
            }
            preferences(context).edit(commit = true) { remove(UNTIL) }
            forgetImages(context)
            if (!isOld) {
                val manager = context.getSystemService(ClipboardManager::class.java)
                withContext(Dispatchers.Main) { runCatching { manager.clearPrimaryClip() } }
            }
            return
        }
    }

    private fun preferences(context: Context) = context.getSharedPreferences("clipboard", Context.MODE_PRIVATE)

    /** Reads the clipboard. Android only allows it to the app that is on the screen and has the focus. */
    suspend fun read(context: Context): Copied? {
        val clip = context.getSystemService(ClipboardManager::class.java).primaryClip
        if (clip == null || clip.itemCount == 0) return null
        val item = clip.getItemAt(0)
        val isSensitive = clip.description.extras?.getBoolean(SENSITIVE) == true
        val uri = item.uri
        // Only a link to a file: it means nothing on another device.
        val isOtherFile = uri != null && uri.scheme == "content" && item.text == null
        val type = uri?.let { imageType(context, it, clip.description) }
        val content =
            if (uri != null && type != null) {
                readAll(context, uri)?.let { ExchangeContent.Image(type, it) }
            } else {
                val text = item.text?.toString() ?: uri?.takeIf { !isOtherFile }?.toString()
                text?.takeIf(String::isNotEmpty)?.let(ExchangeContent::Text)
            }
        return content?.let { Copied(it, isSensitive) }
    }

    /** Images are not encrypted while they can be pasted, so only the last ones stay. */
    fun forgetImages(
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

    private fun directory(context: Context) = File(context.cacheDir, "clipboard").apply { mkdirs() }

    private suspend fun clipOf(
        context: Context,
        content: ExchangeContent,
    ): ClipData? =
        when (content) {
            is ExchangeContent.Text -> {
                ClipData.newPlainText(LABEL, content.v1)
            }

            is ExchangeContent.Image -> {
                withContext(Dispatchers.IO) { imageUri(context, content) }?.let { uri ->
                    ClipData(LABEL, arrayOf(content.mimeType), ClipData.Item(uri))
                }
            }
        }

    private fun imageUri(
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
            forgetImages(context, kept = 1)
            file.writeBytes(image.bytes)
            FileProvider.getUriForFile(context, "${context.packageName}.files", file)
        } catch (problem: IOException) {
            Log.w("Navette", "image not kept: ${problem::class.simpleName}")
            null
        }

    private fun imageType(
        context: Context,
        uri: Uri,
        description: ClipDescription,
    ): String? {
        val known = context.contentResolver.getType(uri)?.takeIf { it.startsWith("image/") }
        return known ?: description.filterMimeTypes("image/*")?.firstOrNull { !it.endsWith("*") }
    }

    private suspend fun readAll(
        context: Context,
        uri: Uri,
    ): ByteArray? =
        withContext(Dispatchers.IO) {
            try {
                context.contentResolver.openInputStream(uri)?.use { input ->
                    ByteArrayOutputStream().also { input.copyAtMost(it, MAX_BYTES + 1L) }.toByteArray()
                }
            } catch (problem: IOException) {
                Log.w("Navette", "image not read: ${problem::class.simpleName}")
                null
            } catch (problem: SecurityException) {
                Log.w("Navette", "image not allowed: ${problem::class.simpleName}")
                null
            }
        }
}
