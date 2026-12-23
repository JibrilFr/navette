package io.github.jibrilfr.navette.platform

import android.content.ContentResolver
import android.content.ContentValues
import android.content.Context
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import android.util.Log
import io.github.jibrilfr.navette.core.IncomingFile
import java.io.File
import java.io.IOException

/** Saves received files in `Download/Navette`, where every file manager shows them. It needs no permission. */
object ReceivedFiles {
    private const val FOLDER = "Navette"

    fun save(
        context: Context,
        file: IncomingFile,
    ): Uri? {
        val resolver = context.contentResolver
        // Android refuses a name that is already there too many times.
        val names = listOf(file.name, "${System.currentTimeMillis()} ${file.name}")
        val uri = names.firstNotNullOfOrNull { reserve(resolver, it, file.mimeType) } ?: return null
        return runCatching {
            val output = resolver.openOutputStream(uri) ?: throw IOException("no output")
            output.use { File(file.path).inputStream().use { input -> input.copyTo(it) } }
            resolver.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
            uri
        }.onFailure { problem ->
            Log.w("Navette", "file not saved: ${problem::class.simpleName}")
            runCatching { resolver.delete(uri, null, null) }
        }.getOrNull()
    }

    /** The storage of Android fails in many ways, and none of them may stop the app. */
    private fun reserve(
        resolver: ContentResolver,
        name: String,
        type: String?,
    ): Uri? =
        runCatching {
            val values =
                ContentValues().apply {
                    put(MediaStore.MediaColumns.DISPLAY_NAME, name)
                    type?.let { put(MediaStore.MediaColumns.MIME_TYPE, it) }
                    put(MediaStore.MediaColumns.RELATIVE_PATH, "${Environment.DIRECTORY_DOWNLOADS}/$FOLDER")
                    put(MediaStore.MediaColumns.IS_PENDING, 1)
                }
            resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
        }.onFailure { Log.w("Navette", "name not reserved: ${it::class.simpleName}") }.getOrNull()
}
