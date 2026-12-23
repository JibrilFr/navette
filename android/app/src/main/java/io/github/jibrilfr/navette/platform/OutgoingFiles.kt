package io.github.jibrilfr.navette.platform

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import android.util.Log
import java.io.File
import java.io.InputStream

/** Files that another app shares. The core needs a path, so each one is copied, sent, then erased. */
object OutgoingFiles {
    /** What another app says of a file. */
    class Described(
        val uri: Uri,
        val name: String,
        val length: Long? = null,
    )

    /** A file that was opened: it can still be read once the activity that received it is closed. */
    class Opened(
        val name: String,
        val type: String? = null,
        /** How many bytes it has, if the other app says it. */
        val length: Long? = null,
        /** It is null if the file cannot be read. */
        val input: InputStream? = null,
    )

    fun describe(
        context: Context,
        uri: Uri,
    ): Described {
        val (name, length) = answer { if (isForeign(context, uri)) query(context, uri) else null } ?: Pair(null, null)
        return Described(uri, name ?: uri.lastPathSegment?.substringAfterLast('/') ?: "file", length)
    }

    fun open(
        context: Context,
        file: Described,
    ): Opened {
        val resolver = context.contentResolver
        val input = answer { if (isForeign(context, file.uri)) resolver.openInputStream(file.uri) else null }
        val type = if (input == null) null else answer { resolver.getType(file.uri) }
        return Opened(file.name, type, file.length, input)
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

    /** Another app answers here: whatever it does wrong must not stop this one. */
    private fun <T> answer(question: () -> T?): T? =
        runCatching(question)
            .onFailure { Log.w("Navette", "file not opened: ${it::class.simpleName}") }
            .getOrNull()

    private fun query(
        context: Context,
        uri: Uri,
    ): Pair<String?, Long?>? {
        val columns = arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
        return context.contentResolver.query(uri, columns, null, null, null)?.use { row ->
            // Some apps answer with other columns than those that were asked.
            val name = row.getColumnIndex(OpenableColumns.DISPLAY_NAME)
            val length = row.getColumnIndex(OpenableColumns.SIZE)
            val isThere = row.moveToFirst()
            Pair(
                if (isThere && name >= 0 && !row.isNull(name)) row.getString(name) else null,
                if (isThere && length >= 0 && !row.isNull(length)) row.getLong(length) else null,
            )
        }
    }
}
