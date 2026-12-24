package io.github.jibrilfr.navette.platform

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AccessTest {
    @Test
    fun `what is granted is not asked again, whatever was answered before`() =
        assertEquals(Access.GRANTED, access(isGranted = true, wasRefused = true, wantsReason = false))

    @Test
    fun `Android asks the first time, and after a first refusal`() {
        assertEquals(Access.CAN_ASK, access(isGranted = false, wasRefused = false, wantsReason = false))
        assertEquals(Access.CAN_ASK, access(isGranted = false, wasRefused = true, wantsReason = true))
    }

    @Test
    fun `after the last refusal, only the settings can change it`() =
        assertEquals(Access.BLOCKED, access(isGranted = false, wasRefused = true, wantsReason = false))

    @Test
    fun `a refusal is remembered, even when Android answers by itself`() {
        assertTrue(isRefused(wasRefused = false, isGranted = false, isInstant = false, wantsReason = true))
        assertTrue(isRefused(wasRefused = false, isGranted = false, isInstant = true, wantsReason = false))
        assertTrue(isRefused(wasRefused = true, isGranted = false, isInstant = false, wantsReason = false))
        assertFalse(isRefused(wasRefused = false, isGranted = false, isInstant = false, wantsReason = false))
    }

    @Test
    fun `what was allowed only once can be asked again`() {
        val isRefused = isRefused(wasRefused = true, isGranted = true, isInstant = false, wantsReason = false)
        assertFalse(isRefused)
        // Android took it back since.
        assertEquals(Access.CAN_ASK, access(isGranted = false, isRefused, wantsReason = false))
    }
}
