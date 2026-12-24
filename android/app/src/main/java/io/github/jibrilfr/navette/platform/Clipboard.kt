package io.github.jibrilfr.navette.platform

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import android.os.PersistableBundle
import android.os.SystemClock
import android.util.Log
import androidx.core.content.edit
import io.github.jibrilfr.navette.core.ExchangeContent
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream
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
        return place(context, clip, isOneTime)
    }

    /** Puts an image that is already saved on the clipboard. Other apps can only read it once they paste it. */
    suspend fun putFile(
        context: Context,
        image: Uri,
    ): Boolean = place(context, ClipData.newUri(context.contentResolver, LABEL, image), isOneTime = false)

    private suspend fun place(
        context: Context,
        clip: ClipData,
        isOneTime: Boolean,
    ): Boolean {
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
            PastedImages.forget(context)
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

    private suspend fun clipOf(
        context: Context,
        content: ExchangeContent,
    ): ClipData? =
        when (content) {
            is ExchangeContent.Text -> {
                ClipData.newPlainText(LABEL, content.v1)
            }

            is ExchangeContent.Image -> {
                withContext(Dispatchers.IO) { PastedImages.save(context, content) }?.let { uri ->
                    ClipData(LABEL, arrayOf(content.mimeType), ClipData.Item(uri))
                }
            }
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
