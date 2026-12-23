package io.github.jibrilfr.navette.platform

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import android.util.Log
import java.io.File
import java.io.InputStream

/** Files that another app shares. The core needs a path, so each one is copied, sent, then erased. */
object OutgoingFiles {
    /** A file that was opened: it can still be read once the activity that received it is closed. */
    class Opened(
        val name: String,
        val type: String? = null,
        /** How many bytes it has, if the other app says it. */
        val length: Long? = null,
        /** It is null if the file cannot be read. */
        val input: InputStream? = null,
    )

    fun open(
        context: Context,
        uris: List<Uri>,
    ): List<Opened> =
        uris.map { uri ->
            val fallback = uri.lastPathSegment?.substringAfterLast('/') ?: "file"
            // Another app answers here: whatever it does wrong must not stop this one.
            runCatching { if (isForeign(context, uri)) openOne(context, uri, fallback) else null }
                .onFailure { Log.w("Navette", "file not opened: ${it::class.simpleName}") }
                .getOrNull() ?: Opened(fallback)
        }

    /** Where the next file is copied. */
    fun newCopy(context: Context) = File(directory(context).apply { mkdirs() }, System.nanoTime().toString())

    /** Erases what a send that was cut short left behind. */
    fun clearLeftovers(context: Context) {
        directory(context).deleteRecursively()
    }

    private fun directory(context: Context) = File(context.cacheDir, "sending")

    /** A file of the app itself must not leave because another app asked. Android ignores what is before the `@`. */
    private fun isForeign(
        context: Context,
        uri: Uri,
    ) = uri.scheme == "content" &&
        uri.authority?.substringAfterLast('@')?.startsWith(context.packageName) == false

    private fun openOne(
        context: Context,
        uri: Uri,
        fallback: String,
    ): Opened {
        val (name, length) = describe(context, uri)
        val input =
            runCatching { context.contentResolver.openInputStream(uri) }
                .onFailure { Log.w("Navette", "file not read: ${it::class.simpleName}") }
                .getOrNull()
        return Opened(name ?: fallback, context.contentResolver.getType(uri), length, input)
    }

    private fun describe(
        context: Context,
        uri: Uri,
    ): Pair<String?, Long?> {
        val columns = arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
        val described =
            context.contentResolver.query(uri, columns, null, null, null)?.use { row ->
                // Some apps answer with other columns than those that were asked.
                val name = row.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                val length = row.getColumnIndex(OpenableColumns.SIZE)
                val isThere = row.moveToFirst()
                Pair(
                    if (isThere && name >= 0 && !row.isNull(name)) row.getString(name) else null,
                    if (isThere && length >= 0 && !row.isNull(length)) row.getLong(length) else null,
                )
            }
        return described ?: Pair(null, null)
    }
}
