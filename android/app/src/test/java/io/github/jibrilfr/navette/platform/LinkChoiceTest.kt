package io.github.jibrilfr.navette.platform

import org.junit.Assert.assertEquals
import org.junit.Test

class LinkChoiceTest {
    private fun answer(
        isShared: Boolean = true,
        isOn: Boolean = true,
        isInUse: Boolean = true,
        canOpen: Boolean = true,
        canOffer: Boolean = true,
    ) = linkAnswer(isShared, isOn, isInUse, canOpen, canOffer)

    @Test
    fun `a shared link opens by itself`() = assertEquals(LinkAnswer.OPEN, answer())

    @Test
    fun `a link that was only copied never does`() = assertEquals(LinkAnswer.SHOW, answer(isShared = false))

    @Test
    fun `nothing opens when the person turned it off, and nothing is offered`() =
        assertEquals(LinkAnswer.SHOW, answer(isOn = false, canOpen = false))

    @Test
    fun `nothing opens behind a locked screen`() = assertEquals(LinkAnswer.SHOW, answer(isInUse = false))

    @Test
    fun `the permission is offered when it is what is missing`() {
        assertEquals(LinkAnswer.SHOW_AND_OFFER, answer(canOpen = false))
        assertEquals(LinkAnswer.SHOW, answer(canOpen = false, canOffer = false))
    }
}
