package io.github.jibrilfr.navette.ui

import io.github.jibrilfr.navette.Shown
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.DeviceKind
import io.github.jibrilfr.navette.core.Failure
import io.github.jibrilfr.navette.core.Pairing
import io.github.jibrilfr.navette.core.State
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class JoiningTest {
    private val nothing = view(Pairing.None)

    @Test
    fun `joining opens on the camera`() {
        assertEquals(Joining.SCANNING, joining(nothing, isByCode = false, hasCamera = true))
        assertEquals(Joining.TYPING, joining(nothing, isByCode = true, hasCamera = true))
    }

    @Test
    fun `without a camera, the code is typed at once`() =
        assertEquals(Joining.TYPING, joining(nothing, isByCode = false, hasCamera = false))

    @Test
    fun `a code that another app scanned is confirmed`() {
        val scanned = nothing.copy(scanned = "navette://pair/1/code")
        assertEquals(Joining.CONFIRMING, joining(scanned, isByCode = false, hasCamera = true))
        assertEquals(Joining.CONFIRMING, joining(scanned, isByCode = false, hasCamera = false))
    }

    @Test
    fun `the camera only reads the codes of Navette`() {
        assertTrue(isPairingLink("navette://pair/1/code"))
        assertFalse(isPairingLink("https://example.com/navette://pair/1/code"))
        assertFalse(isPairingLink("WIFI:S:home;T:WPA;P:secret;;"))
    }

    @Test
    fun `once the code was read, only the steps are shown`() {
        val opening = view(Pairing.Opening).copy(scanned = "navette://pair/1/code")
        assertEquals(Joining.STEPS, joining(opening, isByCode = false, hasCamera = true))
        assertEquals(Joining.STEPS, joining(opening, isByCode = true, hasCamera = true))
    }

    @Test
    fun `adding a device can wait until the other one has read the code`() {
        assertTrue(isPostponable(Pairing.None))
        assertTrue(isPostponable(Pairing.Showing("navette://pair/1/code")))
        assertTrue(isPostponable(Pairing.ShowingCode("ABCD")))
        assertFalse(isPostponable(Pairing.Comparing(byteArrayOf(1, 2, 3, 4))))
        assertFalse(isPostponable(Pairing.Done))
        assertFalse(isPostponable(Pairing.Failed(Failure.ExpiredCode())))
    }

    @Test
    fun `the other devices are only told about another name`() {
        val device = Device("1", "Pixel", DeviceKind.PHONE, true, true, null, true, true)
        assertFalse(isRenamed(device, "Pixel "))
        assertTrue(isRenamed(device, "Pixel 9"))
    }

    private fun view(pairing: Pairing) = View(Shown(State(null, pairing, emptyList())))
}
