package io.github.jibrilfr.navette.ui

import io.github.jibrilfr.navette.core.Delivery
import io.github.jibrilfr.navette.core.Exchange
import io.github.jibrilfr.navette.core.ExchangeKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class FirstTryTest {
    @Test
    fun `it is for the first devices that are linked, not for one more`() {
        assertTrue(isFirstLink(hasJoined = false, devices = 2))
        assertTrue(isFirstLink(hasJoined = true, devices = 4))
        assertFalse(isFirstLink(hasJoined = false, devices = 3))
    }

    @Test
    fun `it ends when something that was sent arrives`() {
        val sent = exchange(isSent = true, Delivery.Arrived)
        assertEquals(sent, arrived(sent))
        assertNull(arrived(exchange(isSent = false, Delivery.Arrived)))
        assertNull(arrived(exchange(isSent = true, Delivery.Waiting(listOf("PC"), isStored = true))))
        assertNull(arrived(null))
    }

    private fun exchange(
        isSent: Boolean,
        delivery: Delivery,
    ) = Exchange("1", 0uL, isSent, "PC", ExchangeKind.Text("word"), delivery)
}
