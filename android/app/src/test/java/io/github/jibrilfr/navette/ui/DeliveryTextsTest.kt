package io.github.jibrilfr.navette.ui

import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.Delivery
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class DeliveryTextsTest {
    private val devices = listOf("PC")

    @Test
    fun `each state has its own words`() {
        assertEquals(Sentence.Named(R.string.delivery_sending, devices), Delivery.Sending(devices).sentence())
        assertEquals(Sentence.Plain(R.string.delivery_arrived), Delivery.Arrived.sentence())
        assertEquals(Sentence.Plain(R.string.delivery_replaced), Delivery.Replaced.sentence())
        assertEquals(Sentence.Counted(R.plurals.delivery_missed, devices), Delivery.Missed(devices, true).sentence())
        assertEquals(Sentence.Named(R.string.delivery_refused, devices), Delivery.Refused(devices).sentence())
        assertEquals(Sentence.Plain(R.string.delivery_cancelled), Delivery.Cancelled.sentence())
    }

    @Test
    fun `it leaves later from this phone, but arrives later from the relay`() {
        assertEquals(Sentence.Counted(R.plurals.delivery_waiting, devices), Delivery.Waiting(devices, false).sentence())
        assertEquals(Sentence.Counted(R.plurals.delivery_stored, devices), Delivery.Waiting(devices, true).sentence())
    }

    @Test
    fun `nothing is said when nobody knows`() = assertNull(Delivery.Unknown.sentence())

    @Test
    fun `names are listed as in a sentence`() {
        val and = { first: String, last: String -> "$first et $last" }
        assertEquals("", inSentence(emptyList(), and))
        assertEquals("A", inSentence(listOf("A"), and))
        assertEquals("A et B", inSentence(listOf("A", "B"), and))
        assertEquals("A, B et C", inSentence(listOf("A", "B", "C"), and))
    }
}
