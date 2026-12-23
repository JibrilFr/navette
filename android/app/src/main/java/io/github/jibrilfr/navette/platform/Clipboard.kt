package io.github.jibrilfr.navette.platform

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import android.os.Build
import android.os.PersistableBundle
import android.util.Log
import androidx.core.content.FileProvider
import io.github.jibrilfr.navette.core.ExchangeContent
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException
import kotlin.time.Duration.Companion.minutes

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
    private const val MAX_BYTES = 100 * 1024 * 1024
    private val oneTimeLife = 2.minutes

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
        if (isPlaced && isOneTime) {
            // Android does not say when something was pasted, nor what is on the clipboard now.
            val stamp = ++lastPut
            delay(oneTimeLife)
            if (stamp == lastPut) withContext(Dispatchers.Main) { manager.clearPrimaryClip() }
        } else {
            lastPut++
        }
        return isPlaced
    }

    @Volatile private var lastPut = 0

    /** Reads the clipboard. Android only allows it to the app that is on the screen and has the focus. */
    suspend fun read(context: Context): Copied? {
        val clip = context.getSystemService(ClipboardManager::class.java).primaryClip
        if (clip == null || clip.itemCount == 0) return null
        val item = clip.getItemAt(0)
        val isSensitive = clip.description.extras?.getBoolean(SENSITIVE) == true
        val uri = item.uri
        val type = uri?.let { imageType(context, it, clip.description) }
        val content =
            if (uri != null && type != null) {
                readAll(context, uri)?.let { ExchangeContent.Image(type, it) }
            } else {
                val text = item.text?.toString() ?: uri?.toString()
                text?.takeIf(String::isNotEmpty)?.let(ExchangeContent::Text)
            }
        return content?.let { Copied(it, isSensitive) }
    }

    /** Images stay in a private directory as long as they can be pasted. */
    fun clearLeftovers(context: Context) {
        val weekAgo = System.currentTimeMillis() - 7 * 24 * 3_600_000L
        directory(context).listFiles()?.filter { it.lastModified() < weekAgo }?.forEach(File::delete)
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
                    // One more byte than allowed, for the core to say that it is too large.
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                        input.readNBytes(MAX_BYTES + 1)
                    } else {
                        input.readBytes()
                    }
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
