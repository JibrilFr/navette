package io.github.jibrilfr.navette.platform

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import android.util.Log
import io.github.jibrilfr.navette.core.OutgoingFile
import java.io.File
import java.io.IOException

/** Files that another app shares. The core needs a path, so they are copied, sent, then erased. */
object OutgoingFiles {
    /** Copies the files, gives them to [send], and erases the copies. Returns false if one cannot be read. */
    inline fun use(
        context: Context,
        uris: List<Uri>,
        send: (List<OutgoingFile>) -> Unit,
    ): Boolean {
        val directory = createDirectory(context)
        try {
            val files = uris.mapIndexedNotNull { at, uri -> copy(context, uri, File(directory, at.toString())) }
            if (files.isNotEmpty()) send(files)
            return files.size == uris.size
        } finally {
            directory.deleteRecursively()
        }
    }

    fun createDirectory(context: Context): File =
        File(context.cacheDir, "sending/${System.nanoTime()}").apply { mkdirs() }

    fun copy(
        context: Context,
        uri: Uri,
        target: File,
    ): OutgoingFile? {
        // A file of the app itself must not leave because another app asked.
        if (uri.scheme != "content" || uri.authority?.startsWith(context.packageName) == true) return null
        return try {
            val input = context.contentResolver.openInputStream(uri) ?: throw IOException("no input")
            input.use { target.outputStream().use(it::copyTo) }
            val name = name(context, uri) ?: uri.lastPathSegment?.substringAfterLast('/') ?: target.name
            OutgoingFile(target.path, name, context.contentResolver.getType(uri))
        } catch (problem: IOException) {
            Log.w("Navette", "file not read: ${problem::class.simpleName}")
            null
        } catch (problem: SecurityException) {
            Log.w("Navette", "file not allowed: ${problem::class.simpleName}")
            null
        }
    }

    private fun name(
        context: Context,
        uri: Uri,
    ): String? =
        context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst() && !it.isNull(0)) it.getString(0) else null
        }
}
