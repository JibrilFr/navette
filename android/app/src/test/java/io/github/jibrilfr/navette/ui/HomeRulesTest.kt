package io.github.jibrilfr.navette.ui

import io.github.jibrilfr.navette.platform.Right
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class HomeRulesTest {
    private val both = setOf(Right.NOTIFICATIONS, Right.NEARBY)

    @Test
    fun `the notifications are asked once, whatever the answer`() {
        assertEquals(HomeWindow.NOTIFICATIONS, homeWindow(true, false, false, false, false))
        assertEquals(HomeWindow.NONE, homeWindow(true, true, false, false, false))
    }

    @Test
    fun `hiding the permanent notification is offered once, at a later opening`() {
        assertEquals(HomeWindow.NONE, homeWindow(false, true, true, false, false))
        assertEquals(HomeWindow.HIDING, homeWindow(false, true, true, true, false))
        assertEquals(HomeWindow.NONE, homeWindow(false, true, true, true, true))
    }

    @Test
    fun `there is nothing to hide when it is not shown`() =
        assertEquals(HomeWindow.NONE, homeWindow(false, true, false, true, false))

    @Test
    fun `turning the phone is not a new opening`() {
        assertTrue(isNewOpening(null, 5))
        assertFalse(isNewOpening(1_000, 2_000))
        assertTrue(isNewOpening(1_000, 1_000 + 10 * 60 * 1000))
    }

    @Test
    fun `one permission at a time, and what is needed first`() {
        assertEquals(Right.NOTIFICATIONS, rightToOffer(false, both, emptySet()))
        assertEquals(Right.NEARBY, rightToOffer(true, both, emptySet()))
        assertEquals(Right.NEARBY, rightToOffer(false, both, setOf(Right.NOTIFICATIONS)))
    }

    @Test
    fun `what was postponed is not offered again, unless nothing works without it`() {
        assertNull(rightToOffer(false, both, both))
        assertEquals(Right.NEARBY, rightToOffer(true, both, both))
        assertNull(rightToOffer(true, emptySet(), emptySet()))
    }
}
