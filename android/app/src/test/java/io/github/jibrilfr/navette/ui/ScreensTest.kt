package io.github.jibrilfr.navette.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class ScreensTest {
    @Test
    fun `the way back goes one step at a time`() {
        assertEquals(Screens.WAY, parent(Screens.CREATE))
        assertEquals(Screens.WAY, parent(Screens.CREATE_LOCAL))
        assertEquals(Screens.HOME, parent(Screens.WAY))
        assertEquals(Screens.PHONE, parent(Screens.APPS))
        assertEquals(Screens.SETTINGS, parent(Screens.PHONE))
        assertEquals(Screens.HOME, parent(Screens.DEVICE + "1"))
    }
}
