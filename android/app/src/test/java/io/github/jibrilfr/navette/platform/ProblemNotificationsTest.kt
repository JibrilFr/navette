package io.github.jibrilfr.navette.platform

import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.Delivery
import io.github.jibrilfr.navette.core.Exchange
import io.github.jibrilfr.navette.core.ExchangeKind
import io.github.jibrilfr.navette.ui.Sentence
import org.junit.Assert.assertEquals
import org.junit.Test

class ProblemNotificationsTest {
    private val devices = listOf("PC")

    @Test
    fun `without an exchange, it is the answer to a notification`() =
        assertEquals(Sentence.Plain(R.string.answer_not_sent), lostTitle(null))

    @Test
    fun `with an exchange, it is never the answer to a notification`() {
        val states = listOf(Delivery.Unknown, Delivery.Sending(devices), Delivery.Arrived, Delivery.Cancelled)
        for (state in states) assertEquals(Sentence.Plain(R.string.not_delivered), lostTitle(lost(state)))
    }

    @Test
    fun `it names the device that did not get it, or refused it`() {
        val missed = lostTitle(lost(Delivery.Missed(devices, canResend = true)))
        assertEquals(Sentence.Counted(R.plurals.delivery_missed, devices), missed)
        val refused = lostTitle(lost(Delivery.Refused(devices)))
        assertEquals(Sentence.Named(R.string.delivery_refused, devices), refused)
    }

    @Test
    fun `files that stayed for the same reason are told together`() {
        val unsent =
            listOf(
                Unsent("a", devices, R.string.file_unreadable),
                Unsent("b", devices, R.string.file_interrupted),
                Unsent("c", devices, R.string.file_unreadable),
                Unsent("a", listOf("Phone"), R.string.file_unreadable),
            )
        val told =
            listOf(
                UnsentTogether(listOf("a", "c"), devices, R.string.file_unreadable),
                UnsentTogether(listOf("b"), devices, R.string.file_interrupted),
                UnsentTogether(listOf("a"), listOf("Phone"), R.string.file_unreadable),
            )
        assertEquals(told, together(unsent))
    }

    private fun lost(delivery: Delivery) = Exchange("a", 0uL, true, "PC", ExchangeKind.Image, delivery)
}
