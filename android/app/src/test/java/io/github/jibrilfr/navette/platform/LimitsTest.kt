package io.github.jibrilfr.navette.platform

import org.junit.Assert.assertArrayEquals
import org.junit.Test
import java.io.ByteArrayOutputStream

class LimitsTest {
    private val bytes = ByteArray(20_000) { it.toByte() }

    @Test
    fun aShortStreamIsCopiedInFull() = assertArrayEquals(bytes, copied(20_001))

    @Test
    fun aLongStreamStopsAtTheLimit() = assertArrayEquals(bytes.copyOf(9_000), copied(9_000))

    private fun copied(limit: Long) =
        ByteArrayOutputStream().also { bytes.inputStream().copyAtMost(it, limit) }.toByteArray()
}
