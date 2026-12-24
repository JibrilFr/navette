package io.github.jibrilfr.navette.ui

import android.app.Activity
import android.view.WindowManager
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.Network
import io.github.jibrilfr.navette.core.Pairing
import io.github.jibrilfr.navette.core.qrCode
import io.github.jibrilfr.navette.platform.LocalNetwork

/** Shows a code to another device, to add it. [isFirst] when it can also wait: the network was just created. */
@Composable
fun InviteScreen(
    session: Session,
    pairing: Pairing,
    network: Network,
    isFirst: Boolean,
    onDone: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val action = rememberAction()
    var isByCode by rememberSaveable { mutableStateOf(false) }
    val start = { action.run { session.ask { it.invite(isByCode) } } }
    val others = network.devices.filterNot(Device::isThis)
    val before = rememberSaveable { others.map(Device::id) }
    val change = {
        isByCode = !isByCode
        start()
    }
    LaunchedEffect(Unit) { if (pairing == Pairing.None) start() }
    Page(stringResource(R.string.add_device), onDone, modifier) {
        FailureNotice(action.failure)
        if (pairing is Pairing.Showing) {
            SecretWindow()
            Explanation(R.string.invite_text)
            QrCode(pairing.link)
            MainButton(stringResource(R.string.no_camera_there), change, isMain = false)
        } else if (pairing is Pairing.ShowingCode) {
            SecretWindow()
            // The other device looks for this one.
            val lifecycle = LocalLifecycleOwner.current
            LaunchedEffect(lifecycle) {
                lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) { while (true) LocalNetwork.listen(context) }
            }
            CodeToType(pairing.code, network.relay)
            MainButton(stringResource(R.string.show_qr), change, isMain = false)
        } else if (pairing == Pairing.None && action.failure != null) {
            MainButton(stringResource(R.string.retry), start)
        } else {
            PairingSteps(session, pairing, others.find { it.id !in before }, start, onDone)
        }
        if (isFirst && isPostponable(pairing)) LaterButton(onDone)
    }
}

/** Once the other device has read the code, there is nothing left to do later. */
internal fun isPostponable(pairing: Pairing) =
    pairing == Pairing.None || pairing is Pairing.Showing || pairing is Pairing.ShowingCode

@Composable
private fun LaterButton(onClick: () -> Unit) =
    TextButton(onClick, Modifier.fillMaxWidth().heightIn(min = 48.dp)) {
        Text(
            stringResource(R.string.later),
            color = LocalPalette.current.ink,
            style = MaterialTheme.typography.labelLarge,
        )
    }

@Composable
private fun CodeToType(
    code: String,
    relay: String?,
) {
    Explanation(R.string.code_text)
    Frame {
        Text(
            code,
            Modifier.fillMaxWidth().padding(16.dp, 28.dp),
            // On one line, even if the person made the texts of the phone larger: it would be cut.
            autoSize = TextAutoSize.StepBased(maxFontSize = MaterialTheme.typography.displaySmall.fontSize),
            style = MaterialTheme.typography.displaySmall,
            fontFamily = FontFamily.Monospace,
            textAlign = TextAlign.Center,
            maxLines = 1,
        )
    }
    if (relay != null) {
        Text(stringResource(R.string.code_same_network, relay), style = MaterialTheme.typography.bodySmall)
    }
}

/** Always dark on white, whatever the theme: some cameras cannot read the opposite. */
@Composable
private fun QrCode(text: String) {
    val rows = remember(text) { qrCode(text) }
    val description = stringResource(R.string.qr_code)
    Box(Modifier.fillMaxWidth(), Alignment.Center) {
        Box(
            Modifier
                .widthIn(max = 340.dp)
                .fillMaxWidth()
                .aspectRatio(1f)
                .background(Color.White, RoundedCornerShape(24.dp))
                .padding(28.dp)
                .semantics { contentDescription = description },
        ) {
            Canvas(Modifier.matchParentSize()) {
                val side = size.width / rows.size
                rows.forEachIndexed { y, row ->
                    row.forEachIndexed { x, isDark ->
                        // A little larger, so that no line appears between two squares.
                        val square = Size(side + 0.5f, side + 0.5f)
                        if (isDark) drawRect(Color.Black, Offset(x * side, y * side), square)
                    }
                }
            }
        }
    }
}

/** While it is shown, the screen cannot be captured or recorded. */
@Composable
fun SecretWindow() {
    val window = (LocalView.current.context as? Activity)?.window ?: return
    DisposableEffect(window) {
        window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        onDispose { window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE) }
    }
}
