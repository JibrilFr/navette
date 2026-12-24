package io.github.jibrilfr.navette

import io.github.jibrilfr.navette.core.Delivery
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class FollowingTest {
    private val sending = Delivery.Sending(listOf("PC"))
    private val waiting = Delivery.Waiting(listOf("PC"), isStored = false)
    private val stored = Delivery.Waiting(listOf("PC"), isStored = true)

    @Test
    fun `it is followed until it arrives, and each state is told once`() {
        val states = flowOf(waiting, waiting, stored, sending, Delivery.Arrived, Delivery.Unknown)
        assertEquals(listOf(waiting, stored, sending, Delivery.Arrived), runBlocking { states.untilOver().toList() })
    }

    @Test
    fun `an app that starts does not say yet that a device is away`() {
        assertFalse(waiting.canBeTold(isStarting = true))
        assertTrue(waiting.canBeTold(isStarting = false))
        assertTrue(Delivery.Arrived.canBeTold(isStarting = true))
        assertFalse(sending.canBeTold(isStarting = false))
    }

    @Test
    fun `what was forgotten is not followed anymore`() {
        val states = flowOf(sending, Delivery.Unknown, sending)
        assertEquals(listOf(sending, Delivery.Unknown), runBlocking { states.untilOver().toList() })
    }

    @Test
    fun `several files have arrived only when all of them have`() {
        assertEquals(Delivery.Arrived, together(listOf(Delivery.Arrived, Delivery.Arrived)))
        assertEquals(sending, together(listOf(Delivery.Arrived, sending)))
        assertEquals(waiting, together(listOf(Delivery.Arrived, waiting, stored)))
        assertEquals(stored, together(listOf(stored, stored)))
    }

    @Test
    fun `what went wrong is told first`() {
        val missed = Delivery.Missed(listOf("PC"), canResend = true)
        val lost = Delivery.Missed(listOf("PC", "Tablet"), canResend = false)
        assertEquals(lost, together(listOf(sending, missed, lost, Delivery.Arrived)))
        val refused = Delivery.Refused(listOf("PC"))
        assertEquals(refused, together(listOf(refused, waiting, Delivery.Arrived)))
    }

    @Test
    fun `a file that was cancelled does not hide the others`() {
        assertEquals(Delivery.Arrived, together(listOf(Delivery.Cancelled, Delivery.Arrived)))
        assertEquals(Delivery.Cancelled, together(listOf(Delivery.Cancelled)))
        assertEquals(Delivery.Unknown, together(emptyList()))
    }
}
