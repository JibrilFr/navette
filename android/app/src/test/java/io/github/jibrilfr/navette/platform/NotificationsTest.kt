package io.github.jibrilfr.navette.platform

import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.DeviceKind
import io.github.jibrilfr.navette.core.LinkState
import io.github.jibrilfr.navette.core.Network
import io.github.jibrilfr.navette.core.Problem
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class NotificationsTest {
    private val own = device("1", isThis = true)
    private val network = Network(LinkState.Connecting, "https://relay", listOf(own, device("2")), emptyList())

    @Test
    fun `the clipboard can be sent even while the others are away`() = assertTrue(canSend(network))

    @Test
    fun `nothing is offered when nothing can leave`() {
        assertFalse(canSend(null))
        assertFalse(canSend(network.copy(devices = listOf(own))))
        assertFalse(canSend(network.copy(problems = listOf(Problem.REMOVED))))
    }

    private fun device(
        id: String,
        isThis: Boolean = false,
    ) = Device(id, "PC", DeviceKind.DESKTOP, isThis, false, null, true, true)
}
