package io.github.jibrilfr.navette.platform

import org.junit.Assert.assertEquals
import org.junit.Test

class PhotosTest {
    @Test
    fun `a photo that was accepted but is empty was not taken`() {
        assertEquals(Shot.EMPTY, Photos.shot(isAccepted = true, length = 0))
        assertEquals(Shot.TAKEN, Photos.shot(isAccepted = true, length = 1))
    }

    @Test
    fun `without the agreement of the person, nothing is sent`() {
        assertEquals(Shot.GIVEN_UP, Photos.shot(isAccepted = false, length = 0))
        assertEquals(Shot.GIVEN_UP, Photos.shot(isAccepted = false, length = 1))
    }
}
