package io.github.jibrilfr.navette.platform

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
        val values =
            ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, file.name)
                file.mimeType?.let { put(MediaStore.MediaColumns.MIME_TYPE, it) }
                put(MediaStore.MediaColumns.RELATIVE_PATH, "${Environment.DIRECTORY_DOWNLOADS}/$FOLDER")
                put(MediaStore.MediaColumns.IS_PENDING, 1)
            }
        val uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values) ?: return null
        return try {
            val output = resolver.openOutputStream(uri) ?: throw IOException("no output")
            output.use { File(file.path).inputStream().use { input -> input.copyTo(it) } }
            resolver.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
            uri
        } catch (problem: IOException) {
            Log.w("Navette", "file not saved: ${problem::class.simpleName}")
            resolver.delete(uri, null, null)
            null
        }
    }
}
