package io.github.jibrilfr.navette.ui

import io.github.jibrilfr.navette.core.Delivery
import org.junit.Assert.assertEquals
import org.junit.Test

class TripTest {
    private val moves = mutableListOf<Move>()
    private val trip = Trip(moves::add)
    private val waiting = Delivery.Waiting(listOf("PC"), isStored = true)

    @Test
    fun `it leaves once for each thing that is sent`() {
        trip.at(Delivery.Sending(listOf("PC", "Tablet")))
        trip.at(Delivery.Sending(listOf("Tablet")))
        trip.at(Delivery.Arrived)
        assertEquals(listOf(Move.FLY), moves)
    }

    @Test
    fun `it stays while nobody is there, and leaves when it really arrives`() {
        trip.at(waiting)
        trip.at(waiting.copy(isStored = false))
        assertEquals(listOf(Move.PREPARE), moves)
        trip.at(Delivery.Arrived)
        assertEquals(listOf(Move.PREPARE, Move.FLY), moves)
    }

    @Test
    fun `nothing moves for what does not go`() {
        listOf(Delivery.Unknown, Delivery.Cancelled, Delivery.Replaced, Delivery.Refused(listOf("PC")))
            .forEach(trip::at)
        assertEquals(emptyList<Move>(), moves)
    }
}
