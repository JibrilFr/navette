package io.github.jibrilfr.navette

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class CreationTest {
    @Test
    fun `the words are found again as they were`() {
        for (isKeyLeft in listOf(true, false)) {
            val words = Creation.Words("https://relay", "one two", isKeyLeft)
            assertEquals(words, Creation.Words.decoded(words.encoded()))
        }
    }

    @Test
    fun `the words that an older version kept are still read`() =
        assertEquals(Creation.Words("https://relay", "one two"), Creation.Words.decoded("https://relay\none two"))

    @Test
    fun `a relay that waits is found again with its code`() {
        val relay = InstalledRelay("https://relay", "abcd-efgh")
        assertEquals(relay, InstalledRelay.decoded(relay.encoded()))
        assertNull(InstalledRelay.decoded("https://relay"))
        assertNull(Creation.Words.decoded(""))
    }

    @Test
    fun `the setup code is long enough for the relay, and never the same`() {
        val codes = List(50) { newSetupCode() }
        assertEquals(50, codes.toSet().size)
        assertTrue(codes.all { Regex("([a-hjkmnp-z2-9]{4}-){4}[a-hjkmnp-z2-9]{4}").matches(it) })
    }
}
