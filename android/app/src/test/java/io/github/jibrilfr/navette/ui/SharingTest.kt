package io.github.jibrilfr.navette.ui

import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.DeviceKind
import org.junit.Assert.assertEquals
import org.junit.Test

class SharingTest {
    @Test
    fun `the devices to choose from are shown as they are now, in the same order`() {
        val choosing = Sharing.Choosing(listOf(device("2"), device("3"), device("1")))
        val now = listOf(device("1"), device("2", isConnected = false), device("4"))
        assertEquals(Sharing.Choosing(listOf(device("2", isConnected = false), device("1"))), choosing.updated(now))
        assertEquals(Sharing.Sending, Sharing.Sending.updated(now))
    }

    private fun device(
        id: String,
        isConnected: Boolean = true,
    ) = Device(id, "PC", DeviceKind.DESKTOP, false, isConnected, null, true, true)
}
