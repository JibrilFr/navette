package io.github.jibrilfr.navette.ui

import io.github.jibrilfr.navette.core.Delivery
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.DeviceKind
import io.github.jibrilfr.navette.core.Exchange
import io.github.jibrilfr.navette.core.ExchangeKind
import org.junit.Assert.assertEquals
import org.junit.Test

class AgainTest {
    private val devices = listOf(Device("1", "PC", DeviceKind.DESKTOP, false, false, null, true, true))
    private val file = ExchangeKind.File("film.mp4", "")
    private val text = ExchangeKind.Text("hello")

    @Test
    fun `what is still here can be sent again`() = assertEquals(Again.RESEND, again(missed(text, true), devices))

    @Test
    fun `a file that was erased must be chosen again`() =
        assertEquals(Again.CHOOSE, again(missed(file, false), devices))

    @Test
    fun `nothing is offered for a device that left the network`() {
        assertEquals(Again.NO, again(missed(file, false), emptyList()))
        assertEquals(Again.NO, again(missed(text, false), devices))
    }

    @Test
    fun `nothing is offered for what arrived`() =
        assertEquals(Again.NO, again(missed(text, true).copy(delivery = Delivery.Arrived), devices))

    private fun missed(
        kind: ExchangeKind,
        canResend: Boolean,
    ) = Exchange("a", 0uL, true, "PC", kind, Delivery.Missed(listOf("PC"), canResend))
}
