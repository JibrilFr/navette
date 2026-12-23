package io.github.jibrilfr.navette.platform

import android.content.Context
import android.net.Uri
import android.os.Bundle
import android.os.CancellationSignal
import android.os.ParcelFileDescriptor
import android.print.PageRange
import android.print.PrintAttributes
import android.print.PrintDocumentAdapter
import android.print.PrintDocumentInfo
import android.print.PrintManager
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.recoverySheet
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.FileOutputStream
import java.io.IOException

/** The page with the recovery words: the same one is printed and saved. */
class RecoverySheet(
    private val context: Context,
    private val relay: String,
    private val words: String,
) {
    val text: String get() = context.getString(R.string.words_to_copy, relay, words)

    fun pdf(): ByteArray =
        recoverySheet(
            context.getString(R.string.sheet_title),
            context.getString(R.string.sheet_text),
            context.getString(R.string.words_relay, relay),
            words,
        )

    /** Opens the printing screen of Android. [context] must be that of a screen. */
    fun print() {
        val name = context.getString(R.string.sheet_name)
        context.getSystemService(PrintManager::class.java).print(name, Printer(name, pdf()), null)
    }

    /** Writes it where the person chose. Returns whether it worked. */
    suspend fun save(
        to: Uri,
        content: ByteArray,
    ): Boolean =
        withContext(Dispatchers.IO) {
            try {
                context.contentResolver.openOutputStream(to, "wt")?.use { it.write(content) } != null
            } catch (_: IOException) {
                false
            } catch (_: SecurityException) {
                false
            }
        }
}

private class Printer(
    private val name: String,
    private val pdf: ByteArray,
) : PrintDocumentAdapter() {
    override fun onLayout(
        oldAttributes: PrintAttributes?,
        newAttributes: PrintAttributes,
        cancellationSignal: CancellationSignal,
        callback: LayoutResultCallback,
        extras: Bundle?,
    ) {
        val info =
            PrintDocumentInfo
                .Builder("$name.pdf")
                .setContentType(PrintDocumentInfo.CONTENT_TYPE_DOCUMENT)
                .setPageCount(1)
                .build()
        callback.onLayoutFinished(info, false)
    }

    override fun onWrite(
        pages: Array<out PageRange>,
        destination: ParcelFileDescriptor,
        cancellationSignal: CancellationSignal,
        callback: WriteResultCallback,
    ) {
        try {
            FileOutputStream(destination.fileDescriptor).use { it.write(pdf) }
            callback.onWriteFinished(arrayOf(PageRange.ALL_PAGES))
        } catch (error: IOException) {
            callback.onWriteFailed(error.message)
        }
    }
}
