package io.github.jibrilfr.navette.platform

import android.content.Context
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
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.lifecycleScope
import io.github.jibrilfr.navette.NavetteApp
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.Failure
import io.github.jibrilfr.navette.outcome
import io.github.jibrilfr.navette.ui.NavetteTheme
import io.github.jibrilfr.navette.ui.ShareSheet
import io.github.jibrilfr.navette.ui.Sharing
import io.github.jibrilfr.navette.ui.message
import io.github.jibrilfr.navette.ui.names
import io.github.jibrilfr.navette.ui.read
import io.github.jibrilfr.navette.ui.sentence
import io.github.jibrilfr.navette.ui.usesSystemColors
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlin.time.Duration.Companion.seconds

/** Sends what another app shares. The person chooses where, unless they picked a device in the share menu. */
class ShareActivity : ComponentActivity() {
    private val session by lazy { (application as NavetteApp).session }
    private var sharing by mutableStateOf<Sharing>(Sharing.Sending)
    private var isSending = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        if (savedInstanceState?.getBoolean(SENDING) == true) {
            // The screen was turned meanwhile: it is sent only once, and a message tells the result.
            finish()
            return
        }
        setContent { NavetteTheme(usesSystemColors(this)) { ShareSheet(sharing, ::send, ::finish) } }
        lifecycleScope.launch { start() }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putBoolean(SENDING, isSending)
    }

    private suspend fun start() {
        val shown = session.shown.first { it.state != null || it.isBroken }
        val devices =
            shown.state
                ?.network
                ?.devices
                .orEmpty()
                .filterNot(Device::isThis)
        val target = intent.getStringExtra(ShortcutManagerCompat.EXTRA_SHORTCUT_ID) ?: intent.getStringExtra(TARGET)
        val chosen = devices.filter { it.id == target }
        when {
            shown.state?.network == null -> end(getString(R.string.failure_no_network))
            devices.isEmpty() -> end(getString(R.string.failure_no_recipient))
            chosen.isNotEmpty() -> send(chosen)
            target == ShareTargets.ALL -> send(devices)
            else -> sharing = Sharing.Choosing(lastFirst(devices))
        }
    }

    private fun send(devices: List<Device>) {
        if (isSending) return
        isSending = true
        sharing = Sharing.Sending
        val files = files()
        val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
        // It goes on even if the person leaves.
        session.scope.launch(Dispatchers.Main) {
            // Android then suggests first the devices that are used the most.
            val target = devices.singleOrNull()?.id
            ShortcutManagerCompat.reportShortcutUsed(applicationContext, target ?: ShareTargets.ALL)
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
        val departure = outbox.await(outbox.send(files, devices), devices, PATIENCE)
        val unsent = departure?.unsent.orEmpty()
        val names = devices.map(Device::name)
        when {
            departure == null -> end(getString(R.string.sending_goes_on))
            unsent.isEmpty() -> end(told(departure.exchanges))
            lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED) -> sharing = Sharing.Failed(unsent, names)
            else -> ProblemNotifications.notSent(applicationContext, unsent, names)
        }
    }

    /** What happened to it, in words. */
    private suspend fun told(exchanges: List<String>) =
        session.outcome(exchanges).sentence()?.let(resources::read) ?: getString(R.string.sending)

    private fun files(): List<Uri> =
        when (intent.action) {
            Intent.ACTION_SEND_MULTIPLE -> {
                IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
            }

            else -> {
                listOfNotNull(IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java))
            }
        }

    private fun lastFirst(devices: List<Device>): List<Device> {
        val last = preferences().getString(LAST, null)
        return devices.sortedByDescending { it.id == last }
    }

    private fun preferences() = getSharedPreferences("sharing", MODE_PRIVATE)

    private fun end(text: String) {
        Toast.makeText(applicationContext, text, Toast.LENGTH_LONG).show()
        finish()
    }

    companion object {
        private const val TARGET = "io.github.jibrilfr.navette.TARGET"
        private const val LAST = "last"
        private const val SENDING = "sending"

        /** Beyond, the files are large: the person can do something else meanwhile. */
        private val PATIENCE = 2.seconds

        fun intent(
            context: Context,
            files: List<Uri>,
            target: String?,
        ): Intent =
            Intent(context, ShareActivity::class.java)
                .setAction(Intent.ACTION_SEND_MULTIPLE)
                .putParcelableArrayListExtra(Intent.EXTRA_STREAM, ArrayList(files))
                .putExtra(TARGET, target)
    }
}
