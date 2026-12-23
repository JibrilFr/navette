package io.github.jibrilfr.navette.platform

import java.io.InputStream
import java.io.OutputStream

/** What a copy can hold: the core refuses anything larger. Reading one more byte is enough for it to say so. */
internal const val MAX_BYTES = 100 * 1024 * 1024

/** Copies at most [limit] bytes. [onProgress] is given how many were copied, after each step. */
internal fun InputStream.copyAtMost(
    output: OutputStream,
    limit: Long,
    onProgress: (done: Long) -> Unit = {},
) {
    val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
    var left = limit
    while (left > 0) {
        val count = read(buffer, 0, minOf(left, buffer.size.toLong()).toInt())
        if (count < 0) return
        output.write(buffer, 0, count)
        left -= count
        onProgress(limit - left)
    }
}
