package io.github.jibrilfr.navette.platform

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.core.content.IntentCompat
import androidx.core.content.edit
import androidx.core.content.pm.ShortcutManagerCompat
import androidx.lifecycle.lifecycleScope
import io.github.jibrilfr.navette.NavetteApp
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.Failure
import io.github.jibrilfr.navette.ui.DeviceRow
import io.github.jibrilfr.navette.ui.Frame
import io.github.jibrilfr.navette.ui.LinkRow
import io.github.jibrilfr.navette.ui.LocalPalette
import io.github.jibrilfr.navette.ui.NavetteTheme
import io.github.jibrilfr.navette.ui.message
import io.github.jibrilfr.navette.ui.usesSystemColors
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Sends what another app shares. The person chooses where, unless they picked a device in the share menu. */
class ShareActivity : ComponentActivity() {
    private val session by lazy { (application as NavetteApp).session }
    private var choices by mutableStateOf<List<Device>>(emptyList())
    private var isSending = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        if (savedInstanceState?.getBoolean(SENDING) == true) {
            // The screen was turned meanwhile: it is sent only once, and a message tells the result.
            finish()
            return
        }
        setContent { NavetteTheme(usesSystemColors(this)) { Sheet() } }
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
            shown.state?.network == null -> end(R.string.failure_no_network)
            devices.isEmpty() -> end(R.string.failure_no_recipient)
            chosen.isNotEmpty() -> send(chosen)
            target == ShareTargets.ALL -> send(devices)
            else -> choices = lastFirst(devices)
        }
    }

    private fun send(devices: List<Device>) {
        if (isSending) return
        isSending = true
        choices = emptyList()
        val ids = devices.map(Device::id)
        val files = files()
        val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
        // It goes on even if the person leaves. Android then takes back the right to open the files:
        // all are opened first.
        session.scope.launch(Dispatchers.Main) {
            val result =
                try {
                    when {
                        files.isNotEmpty() -> sendFiles(files, ids)
                        text.isNullOrEmpty() -> R.string.nothing_to_send
                        else -> session.ask { it.sendText(text, ids) }.let { R.string.sent }
                    }
                } catch (failure: Failure) {
                    failure.message()
                }
            // Android then suggests first the devices that are used the most.
            ShortcutManagerCompat.reportShortcutUsed(applicationContext, ids.singleOrNull() ?: ShareTargets.ALL)
            if (devices.size == 1) preferences().edit { putString(LAST, ids.first()) }
            end(result)
        }
    }

    private suspend fun sendFiles(
        files: List<Uri>,
        devices: List<String>,
    ): Int =
        withContext(Dispatchers.IO) {
            val opened = OutgoingFiles.open(applicationContext, files)
            val limit = session.ask { it.maxFileLen(devices) }.toLong()
            val areAllRead =
                OutgoingFiles.use(applicationContext, opened, limit) { list ->
                    session
                        .ask { it.sendFiles(list, devices) }
                        .failed
                        .firstOrNull()
                        ?.let { throw it.failure }
                }
            if (areAllRead) R.string.sent else R.string.file_not_read
        }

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

    private fun end(text: Int) {
        Toast.makeText(applicationContext, text, Toast.LENGTH_LONG).show()
        finish()
    }

    @OptIn(ExperimentalMaterial3Api::class)
    @Composable
    private fun Sheet() {
        ModalBottomSheet(::finish, containerColor = LocalPalette.current.background) {
            Column(
                Modifier.fillMaxWidth().padding(20.dp, 0.dp, 20.dp, 20.dp).navigationBarsPadding(),
                Arrangement.spacedBy(16.dp),
                Alignment.CenterHorizontally,
            ) {
                if (choices.isEmpty()) {
                    Text(stringResource(R.string.sending), style = MaterialTheme.typography.titleMedium)
                    CircularProgressIndicator()
                } else {
                    Text(stringResource(R.string.send_to_which), style = MaterialTheme.typography.titleMedium)
                    Frame {
                        if (choices.size > 1) {
                            val all = choices
                            LinkRow(stringResource(R.string.all_devices), R.drawable.ic_stat_navette, { send(all) })
                        }
                        choices.forEach { device -> DeviceRow(device, { send(listOf(device)) }) }
                    }
                }
            }
        }
    }

    companion object {
        private const val TARGET = "io.github.jibrilfr.navette.TARGET"
        private const val LAST = "last"
        private const val SENDING = "sending"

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
