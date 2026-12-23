package io.github.jibrilfr.navette.platform

import org.junit.Assert.assertEquals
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
}
