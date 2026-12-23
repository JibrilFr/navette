package io.github.jibrilfr.navette.ui

import android.content.Context
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.material3.SnackbarResult
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.Exchange
import io.github.jibrilfr.navette.core.Failure
import io.github.jibrilfr.navette.platform.Clipboard
import io.github.jibrilfr.navette.platform.Unsent
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** Sends what the person chooses in the app, and keeps what must be said about it. */
@Stable
class Courier(
    private val context: Context,
    private val session: Session,
    private val scope: CoroutineScope,
    val shuttle: Shuttle,
    picked: MutableState<List<Uri>>,
    unsent: MutableState<List<Unsent>>,
) {
    val clipboard = Journey(session, scope, shuttle)
    val files = Journey(session, scope, shuttle)
    val action = Action(scope)

    /** On its own: what is being sent must not keep the person from leaving. */
    val leaving = Action(scope)
    val messages = Messages(scope)

    /** The files that wait for a device. */
    var picked by picked
        private set

    /** The files that did not leave, until the person has read why. */
    var unsent by unsent
        private set
    internal var openPicker: () -> Unit = {}

    /** The device whose page asked for files. */
    private var target: String? = null

    fun sendClipboard() =
        action.run {
            val copied = Clipboard.read(context)
            if (copied == null) {
                messages.say(context.getString(R.string.clipboard_empty))
            } else {
                clipboard.follow(listOf(session.ask { it.sendClipboard(copied.content, copied.isSensitive, false) }))
            }
        }

    /** Something arrived. If it was sent from outside of these screens, they did not tell it yet. */
    fun show(sent: Exchange) {
        val isTold = action.isRunning || clipboard.has(sent.id) || files.has(sent.id)
        if (!isTold) clipboard.follow(listOf(sent.id))
    }

    fun chooseFiles(device: Device?) {
        target = device?.id
        openPicker()
    }

    internal fun picked(files: List<Uri>) {
        picked = files
        val devices = others()
        // With only one device, there is nothing to ask.
        val chosen = devices.find { it.id == target } ?: devices.singleOrNull()
        if (files.isNotEmpty() && chosen != null) send(listOf(chosen))
    }

    fun send(devices: List<Device>) {
        val uris = picked
        forget()
        scope.launch {
            val outbox = session.outbox
            val departure = outbox.await(outbox.send(uris, devices)) ?: return@launch
            unsent = departure.unsent
            if (departure.exchanges.isNotEmpty()) files.follow(departure.exchanges)
        }
    }

    /** The person closed what was shown. */
    fun forget() {
        picked = emptyList()
        unsent = emptyList()
    }

    fun others(): List<Device> =
        session.shown.value.state
            ?.network
            ?.devices
            .orEmpty()
            .filterNot(Device::isThis)
}

@Composable
fun rememberCourier(
    session: Session,
    onDevice: (Device) -> Unit,
): Courier {
    val context = LocalContext.current
    val resources = LocalResources.current
    val scope = rememberCoroutineScope()
    val shuttle = rememberShuttle()
    val picked = rememberSaveable { mutableStateOf(emptyList<Uri>()) }
    val unsent = rememberSaveable { mutableStateOf(emptyList<Unsent>()) }
    val courier = remember(session, scope) { Courier(context, session, scope, shuttle, picked, unsent) }
    val picker =
        rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments(), courier::picked)
    courier.openPicker = { picker.launch(arrayOf("*/*")) }
    val open by rememberUpdatedState(onDevice)
    LaunchedEffect(courier.action.failure) {
        val failure = courier.action.failure ?: return@LaunchedEffect
        // The clipboard goes nowhere: the page of a device is where it can be changed.
        val device = courier.others().firstOrNull()?.takeIf { failure is Failure.NoRecipient }
        val text = resources.getString(failure.clipboardMessage())
        val answer = courier.messages.host.showSnackbar(text, device?.let { resources.getString(R.string.change) })
        if (answer == SnackbarResult.ActionPerformed && device != null) open(device)
    }
    LaunchedEffect(courier.leaving.failure) {
        courier.leaving.failure?.let { courier.messages.host.showSnackbar(resources.getString(it.message())) }
    }
    return courier
}
