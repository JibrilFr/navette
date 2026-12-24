package io.github.jibrilfr.navette.platform

import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.IntentCompat
import androidx.core.content.edit
import androidx.core.content.pm.ShortcutManagerCompat
import androidx.core.os.BundleCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.lifecycleScope
import io.github.jibrilfr.navette.NavetteApp
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.Failure
import io.github.jibrilfr.navette.outcome
import io.github.jibrilfr.navette.ui.NavetteTheme
import io.github.jibrilfr.navette.ui.ShareSheet
import io.github.jibrilfr.navette.ui.Sharing
import io.github.jibrilfr.navette.ui.chosen
import io.github.jibrilfr.navette.ui.message
import io.github.jibrilfr.navette.ui.read
import io.github.jibrilfr.navette.ui.sentence
import io.github.jibrilfr.navette.ui.startOf
import io.github.jibrilfr.navette.ui.updated
import io.github.jibrilfr.navette.ui.usesSystemColors
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlin.time.Duration.Companion.seconds

/**
 * Sends what another app shares, or a text selected in it. The person chooses where, unless they picked a device in the
 * share menu. Any app can open it: nothing leaves without one of these two choices.
 */
class ShareActivity : ComponentActivity() {
    private val session by lazy { (application as NavetteApp).session }
    private var sharing by mutableStateOf<Sharing>(Sharing.Sending)
    private var isSending = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val failed = savedInstanceState?.let { unsentIn(it) }.orEmpty()
        if (failed.isNotEmpty()) {
            sharing = Sharing.Failed(failed)
        } else if (savedInstanceState?.getBoolean(SENDING) == true) {
            // The screen was turned, or Android stopped the app: it is sent only once, and a message tells the result.
            finish()
            return
        }
        setContent {
            val shown by session.shown.collectAsStateWithLifecycle()
            val devices =
                shown.state
                    ?.network
                    ?.devices
                    .orEmpty()
            NavetteTheme(usesSystemColors(this)) { ShareSheet(sharing.updated(devices), ::send, ::finish) }
        }
        if (failed.isEmpty()) lifecycleScope.launch { start() }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putBoolean(SENDING, isSending)
        (sharing as? Sharing.Failed)?.let { outState.putSerializable(FAILED, ArrayList(it.files)) }
    }

    private fun unsentIn(state: Bundle): List<Unsent> =
        BundleCompat
            .getSerializable(state, FAILED, ArrayList::class.java)
            .orEmpty()
            .filterIsInstance<Unsent>()

    private suspend fun start() {
        val shown = session.shown.first { it.state != null || it.isBroken }
        val devices =
            shown.state
                ?.network
                ?.devices
                .orEmpty()
                .filterNot(Device::isThis)
        val shortcut = intent.getStringExtra(ShortcutManagerCompat.EXTRA_SHORTCUT_ID).takeIf { !intent.isSelection }
        val chosen = chosen(devices, shortcut, ShareTargets.all(this))
        when {
            shown.state?.network == null -> end(getString(R.string.failure_no_network))
            devices.isEmpty() -> end(getString(R.string.failure_no_recipient))
            chosen.isNotEmpty() -> send(chosen)
            else -> sharing = Sharing.Choosing(lastFirst(devices), intent.text()?.let(::startOf))
        }
    }

    private fun send(devices: List<Device>) {
        if (isSending) return
        isSending = true
        sharing = Sharing.Sending
        val files = intent.files()
        val text = intent.text()
        // It goes on even if the person leaves.
        session.scope.launch(Dispatchers.Main) {
            // Android then suggests first the devices that are used the most.
            val target = devices.singleOrNull()?.id
            ShortcutManagerCompat.reportShortcutUsed(applicationContext, target ?: ShareTargets.all(applicationContext))
            if (target != null) preferences().edit { putString(LAST, target) }
            when {
                files.isNotEmpty() -> sendFiles(files, devices)
                text.isNullOrEmpty() -> end(getString(R.string.nothing_to_send))
                else -> sendText(text, devices)
            }
        }
    }

    private suspend fun sendText(
        text: String,
        devices: List<Device>,
    ) {
        val result =
            try {
                val exchange = session.ask { it.sendText(text, devices.map(Device::id)) }
                told(listOf(exchange))
            } catch (failure: Failure) {
                getString(failure.message())
            }
        end(result)
    }

    private suspend fun sendFiles(
        files: List<Uri>,
        devices: List<Device>,
    ) {
        val outbox = session.outbox
        val departure = outbox.await(outbox.send(files, devices), PATIENCE)
        val unsent = departure?.unsent.orEmpty()
        when {
            departure == null -> end(getString(R.string.sending_goes_on))
            unsent.isEmpty() -> end(told(departure.exchanges))
            lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED) -> sharing = Sharing.Failed(unsent)
            else -> ProblemNotifications.notSent(applicationContext, unsent)
        }
    }

    /** What happened to it, in words. */
    private suspend fun told(exchanges: List<String>) =
        session.outcome(exchanges).sentence()?.let(resources::read) ?: getString(R.string.sending)

    private fun lastFirst(devices: List<Device>): List<Device> {
        val last = preferences().getString(LAST, null)
        return devices.sortedByDescending { it.id == last }
    }

    private fun preferences() = getSharedPreferences("sharing", MODE_PRIVATE)

    private fun end(text: String) {
        Toast.makeText(applicationContext, text, Toast.LENGTH_LONG).show()
        finish()
    }

    private companion object {
        const val LAST = "last"
        const val SENDING = "sending"
        const val FAILED = "failed"

        /** Beyond, the files are large: the person can do something else meanwhile. */
        val PATIENCE = 2.seconds
    }
}

/** The files that another app shares, one or several. */
internal fun Intent.files(): List<Uri> =
    if (action == Intent.ACTION_SEND_MULTIPLE) {
        IntentCompat.getParcelableArrayListExtra(this, Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
    } else {
        listOfNotNull(IntentCompat.getParcelableExtra(this, Intent.EXTRA_STREAM, Uri::class.java))
    }

/** The person selected a text, and chose this app in its menu. */
internal val Intent.isSelection get() = action == Intent.ACTION_PROCESS_TEXT

/** The text to send. With files, there is none: only the files leave. */
internal fun Intent.text(): String? =
    getCharSequenceExtra(if (isSelection) Intent.EXTRA_PROCESS_TEXT else Intent.EXTRA_TEXT)
        ?.toString()
        ?.takeIf { files().isEmpty() }
