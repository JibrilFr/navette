package io.github.jibrilfr.navette.ui

import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.Failure
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test

class CloudflareKeyTest {
    private fun after(failure: Failure?): String {
        val key = PastedKey().apply { field.setTextAndPlaceCursorAtEnd("key") }
        if (failure == null) {
            runBlocking { key.use { assertEquals("key", it) } }
        } else {
            assertThrows(Failure::class.java) { runBlocking { key.use { throw failure } } }
        }
        return key.field.text.toString()
    }

    @Test
    fun `the key is forgotten once it was used`() = assertEquals("", after(null))

    @Test
    fun `a key that cannot work is forgotten`() {
        assertEquals("", after(Failure.InvalidKey()))
        assertEquals("", after(Failure.SeveralAccounts()))
    }

    @Test
    fun `the person does not paste it again when only the connection failed`() =
        assertEquals("key", after(Failure.Unreachable()))

    @Test
    fun `it says who does not answer`() {
        assertEquals(R.string.cloudflare_unreachable, Failure.Unreachable().cloudflareMessage())
        assertEquals(R.string.github_unreachable, Failure.Unreachable().updateMessage())
        assertEquals(R.string.failure_invalid_key, Failure.InvalidKey().cloudflareMessage())
        assertEquals(R.string.failure_damaged, Failure.Damaged().updateMessage())
    }
}
