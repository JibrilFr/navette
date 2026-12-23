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
    private val steady = SteadyTransfers()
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
    fun `a file is shown once while the core prepares it`() {
        val copy = moving(9).copy(id = "copy-1", stage = TransferStage.PREPARING)
        val prepared = moving(1).copy(stage = TransferStage.PREPARING)
        assertEquals(listOf(copy), joined(listOf(copy), emptyList()))
        assertEquals(listOf(prepared), joined(listOf(copy), listOf(prepared)))
    }

    @Test
    fun `what was sent ended when its exchange did`() {
        val sent = moving(100)
        assertFalse(hasEnded(sent, 0, listOf(exchange(true, Delivery.Sending(listOf("PC"))))))
        assertTrue(hasEnded(sent, 0, listOf(exchange(true, Delivery.Arrived))))
        assertTrue(hasEnded(sent, 0, emptyList()))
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
    ) = steady.update(transfers.toList(), now) { _, _ -> isOver }

    private fun moving(done: Int) =
        Transfer("a", true, "PC", "film.mp4", TransferStage.MOVING, done.toULong(), 100uL, 5uL)

    private fun exchange(
        isSent: Boolean,
        delivery: Delivery,
    ) = Exchange("a", 2_000uL, isSent, "PC", ExchangeKind.File("film.mp4", ""), delivery)
}
