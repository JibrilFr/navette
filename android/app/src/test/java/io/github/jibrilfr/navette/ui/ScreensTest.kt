package io.github.jibrilfr.navette.ui

import io.github.jibrilfr.navette.Creation
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.Shown
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.DeviceKind
import io.github.jibrilfr.navette.core.LinkState
import io.github.jibrilfr.navette.core.Network
import io.github.jibrilfr.navette.core.Pairing
import io.github.jibrilfr.navette.core.State
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ScreensTest {
    private val linked = view(network(device("1")))
    private val alone = view(null)

    @Test
    fun `the way back goes one step at a time`() {
        assertEquals(Screens.WAY, parent(Screens.CREATE))
        assertEquals(Screens.WAY, parent(Screens.CREATE_LOCAL))
        assertEquals(Screens.JOIN, parent(Screens.JOIN_CODE))
        assertEquals(Screens.HOME, parent(Screens.RELAY))
        assertEquals(Screens.HOME, parent(Screens.WAY))
        assertEquals(Screens.PHONE, parent(Screens.APPS))
        assertEquals(Screens.SETTINGS, parent(Screens.PHONE))
        assertEquals(Screens.HOME, parent(Screens.DEVICE + "1"))
    }

    @Test
    fun `Android decides what is behind the first screens`() =
        listOf(Screens.HOME, Screens.WELCOME, Screens.WORDS, Screens.BROKEN).forEach { assertNull(parent(it)) }

    @Test
    fun `the way back is always a step back`() =
        listOf(
            Screens.CREATE,
            Screens.JOIN_CODE,
            Screens.RELAY,
            Screens.PHONE,
            Screens.APPS,
            Screens.HISTORY,
            Screens.INVITE,
            Screens.DEVICE + "1",
        ).forEach { assertTrue(it, depth(parent(it)!!) < depth(it)) }

    @Test
    fun `a device without a network is welcomed`() {
        assertEquals(Screens.WELCOME, destination(Screens.HOME, alone))
        assertEquals(Screens.WELCOME, destination(Screens.SETTINGS, alone))
        assertEquals(Screens.WAY, destination(Screens.WAY, alone))
        assertEquals(Screens.JOIN, destination(Screens.JOIN, alone))
    }

    @Test
    fun `a device with a network opens its screens`() {
        assertEquals(Screens.HOME, destination(Screens.WAY, linked))
        assertEquals(Screens.HISTORY, destination(Screens.HISTORY, linked))
        assertEquals(Screens.DEVICE + "1", destination(Screens.DEVICE + "1", linked))
        assertEquals(Screens.HOME, destination(Screens.DEVICE + "removed", linked))
    }

    @Test
    fun `joining stays in sight until the person has read that it worked`() {
        assertEquals(Screens.JOIN, destination(Screens.JOIN, view(network(), Pairing.Done)))
        assertEquals(Screens.HOME, destination(Screens.JOIN, linked))
        assertEquals(Screens.JOIN_CODE, destination(Screens.JOIN_CODE, view(network(), Pairing.Done)))
        assertEquals(Screens.HOME, destination(Screens.JOIN_CODE, linked))
    }

    @Test
    fun `a new network asks for the name, then for another device`() {
        assertEquals(listOf(Screens.FIRST_NAME, Screens.FIRST_INVITE, Screens.HOME), stepsAfter(Screens.WORDS))
        assertEquals(listOf(Screens.FIRST_NAME, Screens.FIRST_INVITE, Screens.HOME), stepsAfter(Screens.CREATE_LOCAL))
    }

    @Test
    fun `whoever finds their devices only gives a name`() =
        listOf(Screens.JOIN, Screens.JOIN_CODE, Screens.RECOVER).forEach {
            assertEquals(it, listOf(Screens.NAME, Screens.HOME), stepsAfter(it))
        }

    @Test
    fun `a device that is added later is the only step`() =
        assertEquals(listOf(Screens.HOME), stepsAfter(Screens.INVITE))

    @Test
    fun `the steps of the first launch move forward`() =
        listOf(Screens.WORDS, Screens.CREATE_LOCAL, Screens.JOIN, Screens.JOIN_CODE, Screens.RECOVER).forEach {
            val steps = listOf(it) + stepsAfter(it)
            assertEquals(steps, steps.sortedBy(::depth))
        }

    @Test
    fun `the name needs a network`() {
        assertEquals(Screens.FIRST_NAME, destination(Screens.CREATE_LOCAL, linked))
        assertEquals(Screens.CREATE_LOCAL, destination(Screens.CREATE_LOCAL, alone))
        assertEquals(Screens.NAME, destination(Screens.NAME, linked))
        assertEquals(Screens.WELCOME, destination(Screens.NAME, alone))
        assertEquals(Screens.WELCOME, destination(Screens.FIRST_INVITE, alone))
    }

    @Test
    fun `going back gives up a pairing as a whole`() {
        assertEquals(Screens.JOIN, previous(Screens.JOIN_CODE, alone))
        assertEquals(Screens.HOME, previous(Screens.JOIN_CODE, view(null, Pairing.Opening)))
        assertEquals(Screens.HOME, previous(Screens.JOIN, alone))
    }

    @Test
    fun `the words come first, and nothing replaces them`() {
        val words = linked.copy(creation = Creation.Words("relay", "words"))
        for (asked in listOf(Screens.HOME, Screens.CREATE)) assertEquals(Screens.WORDS, destination(asked, words))
        assertEquals(Screens.CREATE, destination(Screens.HOME, linked.copy(creation = Creation.Running(true))))
        assertEquals(Screens.CREATE, destination(Screens.HOME, linked.copy(creation = Creation.Running(false))))
    }

    @Test
    fun `nothing is shown before the network was read`() {
        assertEquals(Screens.NONE, destination(Screens.HOME, View(Shown())))
        assertEquals(Screens.BROKEN, destination(Screens.HOME, View(Shown(isBroken = true))))
    }

    @Test
    fun `a scanned code waits until the network was read`() {
        assertEquals(Scanned.WAITING, scanned(Screens.HOME, View(Shown())))
        assertEquals(Scanned.ALREADY_LINKED, scanned(Screens.HOME, linked))
        assertEquals(Scanned.JOINING, scanned(Screens.HOME, alone))
    }

    @Test
    fun `a scanned code does not interrupt what the person does`() {
        assertEquals(Scanned.IGNORED, scanned(Screens.WAY, alone))
        assertEquals(Scanned.IGNORED, scanned(Screens.HOME, alone.copy(creation = Creation.Running(isWithKey = true))))
        assertEquals(Scanned.IGNORED, scanned(Screens.JOIN, view(null, Pairing.Opening)))
        assertEquals(Scanned.IGNORED, scanned(Screens.RECOVER, alone))
        assertEquals(Scanned.JOINING, scanned(Screens.JOIN, alone))
        assertEquals(Scanned.JOINING, scanned(Screens.JOIN_CODE, alone))
    }

    @Test
    fun `the flame says whether something can leave`() {
        assertEquals(Flame.FULL, flameOf(network(device("1", isConnected = true))))
        assertEquals(Flame.SMALL, flameOf(network(device("1"))))
        assertEquals(Flame.OFF, flameOf(network(device("1")).copy(link = LinkState.Connecting)))
    }

    @Test
    fun `this device does not make the flame larger`() {
        val own = device("0", isConnected = true).copy(isThis = true)
        assertEquals(Flame.SMALL, flameOf(network(own)))
        assertFalse(isUnderSky(Screens.SETTINGS))
    }

    private fun stepsAfter(screen: String) =
        generateSequence(next(screen)) { step -> next(step).takeIf { step != Screens.HOME } }.toList()

    private fun view(
        network: Network?,
        pairing: Pairing = Pairing.None,
    ) = View(Shown(State(network, pairing, emptyList())))

    @Test
    fun `nothing goes over the Internet without the relay`() {
        val connected = network()
        assertEquals(R.string.over_the_internet, wayOf(connected))
        assertNull(wayOf(connected.copy(link = LinkState.Connecting)))
        assertEquals(R.string.on_local_network, wayOf(connected.copy(link = LinkState.Local, relay = null)))
    }

    private fun network(vararg devices: Device) =
        Network(LinkState.Connected, "https://relay", devices.toList(), emptyList())

    private fun device(
        id: String,
        isConnected: Boolean = false,
    ) = Device(id, "PC", DeviceKind.DESKTOP, false, isConnected, null, true, true)
}
