package io.github.jibrilfr.navette.platform

import io.github.jibrilfr.navette.core.Delivery
import io.github.jibrilfr.navette.core.Exchange
import io.github.jibrilfr.navette.core.ExchangeKind
import io.github.jibrilfr.navette.core.Transfer
import io.github.jibrilfr.navette.core.TransferStage
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SteadyTransfersTest {
    private val replaced = mutableListOf<Pair<String, String>>()
    private val steady = SteadyTransfers { before, after -> replaced += before to after }
    private var isOver = false

    @Test
    fun `a short cut does not make it blink`() {
        show(0, moving(40))
        assertEquals(listOf(moving(40).copy(speed = 0u)), show(200))
        assertEquals(listOf(moving(41)), show(3_000, moving(41)))
    }

    @Test
    fun `it leaves the screen when it does not move for long`() {
        show(0, moving(40))
        assertEquals(1, show(9_999).size)
        assertEquals(1L, steady.nextChange(9_999))
        assertEquals(emptyList<Transfer>(), show(10_000))
        assertNull(steady.nextChange(10_000))
    }

    @Test
    fun `it goes on from where it was, not from the beginning`() {
        show(0, moving(40))
        show(20_000)
        assertEquals(40uL, show(30_000, moving(0)).single().done)
        assertEquals(42uL, show(30_200, moving(42)).single().done)
    }

    @Test
    fun `it says when it really starts again`() {
        show(0, moving(40))
        show(1_000)
        show(2_000, moving(0))
        assertEquals(3uL, show(8_000, moving(3)).single().done)
    }

    @Test
    fun `what ended leaves at once`() {
        show(0, moving(100))
        isOver = true
        assertEquals(emptyList<Transfer>(), show(100))
    }

    @Test
    fun `leaving after being prepared is not going back`() {
        show(0, moving(100).copy(stage = TransferStage.PREPARING))
        assertEquals(1uL, show(100, moving(1)).single().done)
    }

    @Test
    fun `a file stays the same one from its copy to its departure`() {
        val copied = followed(0, copy("copy-1")).single()
        assertEquals(listOf(copied), followed(100))
        val prepared = moving(1).copy(stage = TransferStage.PREPARING)
        assertEquals(listOf(Followed(copied.key, 0, prepared)), followed(200, prepared))
        assertEquals(listOf("copy-1" to "a"), replaced)
        assertEquals(copied.key, followed(300, moving(2)).single().key)
    }

    @Test
    fun `two files with the same name stay two files`() {
        val (first, second) = followed(0, copy("copy-1"), copy("copy-2"))
        // The first one leaves while the second one is still copied.
        val shown = followed(100, copy("copy-2"), moving(1))
        assertEquals(setOf(first.key, second.key), shown.map(Followed::key).toSet())
        assertEquals("a", shown.single { it.key == first.key }.transfer.id)
        assertEquals(second.key, followed(200, moving(1), moving(1).copy(id = "b")).last().key)
        assertEquals(listOf("copy-1" to "a", "copy-2" to "b"), replaced)
    }

    @Test
    fun `a copy that failed leaves, and is not taken for a later file`() {
        followed(0, copy("copy-1"))
        assertEquals(1, followed(1_499).size)
        assertEquals(emptyList<Followed>(), followed(1_500))
        followed(2_000, moving(1))
        assertTrue(replaced.isEmpty())
    }

    @Test
    fun `only what lasts is told`() {
        val shown = followed(1_000, moving(1))
        assertTrue(lasting(shown, 3_999).isEmpty())
        assertEquals(shown, lasting(shown, 4_000))
    }

    @Test
    fun `many transfers do not take all the notifications`() {
        val many = (1..40).map { Followed(it, 0, moving(1)) }
        assertEquals(many.take(MOST), lasting(many, 60_000))
    }

    @Test
    fun `what was sent ended when its exchange did`() {
        val sent = moving(100)
        assertFalse(hasEnded(sent, 0, listOf(exchange(true, Delivery.Sending(listOf("PC"))))))
        assertTrue(hasEnded(sent, 0, listOf(exchange(true, Delivery.Arrived))))
        assertTrue(hasEnded(sent, 0, emptyList()))
        // It has no exchange yet.
        assertFalse(hasEnded(sent.copy(stage = TransferStage.PREPARING), 0, emptyList()))
    }

    @Test
    fun `what is received ended when it is in the exchanges`() {
        val received = moving(100).copy(isSent = false)
        assertFalse(hasEnded(received, 0, emptyList()))
        assertTrue(hasEnded(received, 1_000, listOf(exchange(false, Delivery.Unknown))))
        // The same name, received before.
        assertFalse(hasEnded(received, 5_000, listOf(exchange(false, Delivery.Unknown))))
    }

    private fun show(
        now: Long,
        vararg transfers: Transfer,
    ) = followed(now, *transfers).map(Followed::transfer)

    private fun followed(
        now: Long,
        vararg transfers: Transfer,
    ) = steady.update(transfers.toList(), now) { _, _ -> isOver }

    private fun copy(id: String) = moving(9).copy(id = id, stage = TransferStage.PREPARING, speed = 0u)

    private fun moving(done: Int) =
        Transfer("a", true, "PC", "film.mp4", TransferStage.MOVING, done.toULong(), 100uL, 5uL)

    private fun exchange(
        isSent: Boolean,
        delivery: Delivery,
    ) = Exchange("a", 2_000uL, isSent, "PC", ExchangeKind.File("film.mp4", ""), delivery)
}
