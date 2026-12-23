package io.github.jibrilfr.navette.platform

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import android.util.Log
import io.github.jibrilfr.navette.core.OutgoingFile
import java.io.File
import java.io.InputStream

/** Files that another app shares. The core needs a path, so they are copied, sent, then erased. */
object OutgoingFiles {
    /** A file that was opened: it can still be read once the activity that received it is closed. */
    class Opened(
        val name: String,
        val type: String?,
        val input: InputStream,
    )

    /** Opens the files. One that cannot be read is null. */
    fun open(
        context: Context,
        uris: List<Uri>,
    ): List<Opened?> =
        uris.map { uri ->
            // Another app answers here: whatever it does wrong must not stop this one.
            runCatching { if (isForeign(context, uri)) openOne(context, uri) else null }
                .onFailure { Log.w("Navette", "file not opened: ${it::class.simpleName}") }
                .getOrNull()
        }

    /**
     * Copies the files, up to [limit] bytes each, gives them to [send], and erases the copies. Returns false if one
     * could not be read.
     */
    inline fun use(
        context: Context,
        opened: List<Opened?>,
        limit: Long,
        send: (List<OutgoingFile>) -> Unit,
    ): Boolean {
        val directory = File(directory(context), System.nanoTime().toString()).apply { mkdirs() }
        try {
            val files =
                opened.mapIndexedNotNull { at, file ->
                    file?.let { copy(it, File(directory, at.toString()), limit) }
                }
            if (files.isNotEmpty()) send(files)
            return files.size == opened.size
        } finally {
            directory.deleteRecursively()
        }
    }

    /** Erases what a send that was cut short left behind. */
    fun clearLeftovers(context: Context) {
        directory(context).deleteRecursively()
    }

    fun directory(context: Context) = File(context.cacheDir, "sending")

    fun copy(
        file: Opened,
        target: File,
        limit: Long,
    ): OutgoingFile? =
        runCatching {
            file.input.use { input -> target.outputStream().use { input.copyAtMost(it, limit + 1) } }
            OutgoingFile(target.path, file.name, file.type)
        }.onFailure { Log.w("Navette", "file not read: ${it::class.simpleName}") }.getOrNull()

    /** A file of the app itself must not leave because another app asked. Android ignores what is before the `@`. */
    private fun isForeign(
        context: Context,
        uri: Uri,
    ) = uri.scheme == "content" &&
        uri.authority?.substringAfterLast('@')?.startsWith(context.packageName) == false

    private fun openOne(
        context: Context,
        uri: Uri,
    ): Opened? {
        val name = name(context, uri) ?: uri.lastPathSegment?.substringAfterLast('/') ?: "file"
        val type = context.contentResolver.getType(uri)
        return context.contentResolver.openInputStream(uri)?.let { Opened(name, type, it) }
    }

    private fun name(
        context: Context,
        uri: Uri,
    ): String? =
        context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst() && !it.isNull(0)) it.getString(0) else null
        }
}
