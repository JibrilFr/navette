package io.github.jibrilfr.navette.platform

import io.github.jibrilfr.navette.core.TransferStage
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.InputStream
import java.io.OutputStream

class CopiesTest {
    private val copies = Copies()
    private val large = 12L * 1024 * 1024
    private val nowhere = OutputStream.nullOutputStream()

    @Test
    fun `a large file is shown while it is copied`() {
        val seen = mutableListOf<Long>()
        copy(large) { copies.shown.value.forEach { seen += it.done.toLong() } }
        assertTrue(seen.isNotEmpty())
        assertEquals(seen.sorted(), seen)
        assertEquals(emptyList<Any>(), copies.shown.value)
    }

    @Test
    fun `it is shown like a transfer that is prepared`() {
        var isPrepared = false
        copy(large) { isPrepared = copies.shown.value.all { it.stage == TransferStage.PREPARING && it.isSent } }
        assertTrue(isPrepared)
    }

    @Test
    fun `a small file is not shown`() = copy(1024) { assertEquals(emptyList<Any>(), copies.shown.value) }

    @Test
    fun `a file of an unknown size is shown once it is large`() {
        for (said in listOf(null, -1L, 0L, 1024L)) {
            var isShown = false
            copy(large, said) { isShown = isShown || copies.shown.value.isNotEmpty() }
            assertTrue("$said", isShown)
            copy(1024, said) { assertEquals(emptyList<Any>(), copies.shown.value) }
        }
    }

    @Test(expected = StoppedByPerson::class)
    fun `the person can stop it`() =
        copy(large, null) {
            val id =
                copies.shown.value
                    .firstOrNull()
                    ?.id ?: return@copy
            assertTrue(copies.stop(id))
        }

    @Test
    fun `it does not stop what it does not know`() = assertFalse(copies.stop("other"))

    /** Copies zeros. [onRead] is called each time more is needed. */
    private fun copy(
        length: Long,
        said: Long? = length,
        onRead: () -> Unit,
    ) {
        val file = OutgoingFiles.Opened("film.mp4", null, said, null)
        copies.copy(file, "PC", Zeros(length, onRead), nowhere, Long.MAX_VALUE)
    }

    private class Zeros(
        private var left: Long,
        private val onRead: () -> Unit,
    ) : InputStream() {
        override fun read() = if (left-- > 0) 0 else -1

        override fun read(
            to: ByteArray,
            start: Int,
            length: Int,
        ): Int {
            onRead()
            val count = minOf(left, length.toLong()).toInt()
            left -= count
            return if (count == 0) -1 else count
        }
    }
}
