package io.github.jibrilfr.navette.ui

import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.DeviceKind
import org.junit.Assert.assertEquals
import org.junit.Test

class SharingTest {
    @Test
    fun `the devices to choose from are shown as they are now, in the same order`() {
        val choosing = Sharing.Choosing(listOf(device("2"), device("3"), device("1")), "text")
        val now = listOf(device("1"), device("2", isConnected = false), device("4"))
        val expected = Sharing.Choosing(listOf(device("2", isConnected = false), device("1")), "text")
        assertEquals(expected, choosing.updated(now))
        assertEquals(Sharing.Sending, Sharing.Sending.updated(now))
    }

    @Test
    fun `nothing leaves before the person chose a device`() {
        val devices = listOf(device("1"), device("2"))
        assertEquals(devices.takeLast(1), chosen(devices, "2", "secret"))
        assertEquals(devices, chosen(devices, "secret", "secret"))
        for (unknown in listOf(null, "all", "")) assertEquals(emptyList<Device>(), chosen(devices, unknown, "secret"))
        // Even if there is only one.
        assertEquals(emptyList<Device>(), chosen(devices.take(1), null, "secret"))
    }

    @Test
    fun `the person sees the start of the text`() {
        assertEquals("one two three", startOf(listOf("", " one", "", "", " two three").joinToString("\n")))
        assertEquals(500, startOf("a".repeat(100_000)).length)
    }

    private fun device(
        id: String,
        isConnected: Boolean = true,
    ) = Device(id, "PC", DeviceKind.DESKTOP, false, isConnected, null, true, true)
}
