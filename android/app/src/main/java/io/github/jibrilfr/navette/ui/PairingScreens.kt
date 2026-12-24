package io.github.jibrilfr.navette.ui

import android.app.Activity
import android.view.WindowManager
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.retain.retain
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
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
import io.github.jibrilfr.navette.platform.Access
import io.github.jibrilfr.navette.platform.LocalNetwork
import io.github.jibrilfr.navette.platform.Right
import kotlinx.coroutines.launch

/** Shows a code to another device, to add it. */
@Composable
fun InviteScreen(
    session: Session,
    pairing: Pairing,
    network: Network,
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
    }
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

/**
 * Joins the network of the device that shows a code. [scanned] is a code that another app scanned, and [other] is the
 * device that let this one in, once it is known.
 */
@Composable
fun JoinScreen(
    session: Session,
    pairing: Pairing,
    scanned: String?,
    other: Device?,
    rights: Rights,
    onBack: () -> Unit,
    onDone: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val action = rememberAction()
    // It survives a turn of the screen, but is never written anywhere.
    var code by retain { mutableStateOf("") }
    var relay by rememberSaveable { mutableStateOf("") }
    var name by rememberSaveable { mutableStateOf(defaultName(context)) }
    var isScanning by rememberSaveable { mutableStateOf(false) }
    // The camera is only spoken of once the person needed it.
    var isCameraRefused by rememberSaveable { mutableStateOf(false) }
    val scan = rememberAction()
    val join = { text: String ->
        isScanning = false
        action.run {
            rights.ask(Right.NEARBY)
            session.scope.launch { LocalNetwork.listen(context) }
            session.ask { it.join(text, relay, name, deviceKind(context)) }
        }
    }
    Page(stringResource(R.string.welcome_join), onBack, modifier) {
        if (pairing != Pairing.None) {
            PairingSteps(session, pairing, other, { action.run { session.ask { it.closePairing() } } }, onDone)
            return@Page
        }
        Explanation(if (scanned == null) R.string.join_text else R.string.scanned_text)
        NameField(name, { name = it })
        if (scanned != null) {
            // Only the person starts it: any app can open such a link.
            FailureNotice(action.failure)
            MainButton(
                stringResource(R.string.join_button),
                { join(scanned) },
                isEnabled = name.isNotBlank(),
                isBusy = action.isRunning,
            )
            NearbyNotice(rights)
            return@Page
        }
        if (isScanning && rights.isGranted(Right.CAMERA)) {
            Scanner(join, Modifier.fillMaxWidth().aspectRatio(1f).clip(RoundedCornerShape(24.dp)))
        } else {
            MainButton(
                stringResource(R.string.scan),
                {
                    scan.run {
                        isScanning = rights.ask(Right.CAMERA)
                        isCameraRefused = !isScanning
                    }
                },
                isEnabled = name.isNotBlank(),
                isBusy = action.isRunning,
            )
            if (isCameraRefused && !rights.isGranted(Right.CAMERA)) {
                RightNotice(R.string.camera_refused, {
                    scan.run {
                        rights.allow(Right.CAMERA)
                        isScanning = rights.isGranted(Right.CAMERA)
                    }
                })
            }
        }
        Field(
            code,
            { code = it },
            R.string.code_field,
            keyboard =
                KeyboardOptions(KeyboardCapitalization.Characters, autoCorrectEnabled = false, KeyboardType.Ascii),
        )
        Field(
            relay,
            { relay = it },
            R.string.relay_address,
            keyboard = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Uri),
            help = R.string.relay_if_far,
        )
        FailureNotice(action.failure)
        MainButton(
            stringResource(R.string.join_button),
            { join(code) },
            isMain = false,
            isEnabled = code.isNotBlank() && name.isNotBlank(),
            isBusy = action.isRunning,
        )
        NearbyNotice(rights)
    }
}

/** Finding a device on the same network needs a permission: says so before Android asks, or once it was refused. */
@Composable
internal fun NearbyNotice(rights: Rights) {
    val scope = rememberCoroutineScope()
    when (rights.access(Right.NEARBY)) {
        Access.GRANTED -> {}

        Access.CAN_ASK -> {
            Explanation(R.string.nearby_explained)
        }

        Access.BLOCKED -> {
            RightNotice(R.string.nearby_needed, { scope.launch { rights.allow(Right.NEARBY) } })
        }
    }
}

/** What both devices show once the code was read. */
@Composable
private fun PairingSteps(
    session: Session,
    pairing: Pairing,
    other: Device?,
    onRetry: () -> Unit,
    onDone: () -> Unit,
) {
    val answer = rememberAction()
    // They stay in sight until the other device answers too: the person may still be comparing.
    var icons by remember { mutableStateOf(ByteArray(0)) }
    if (pairing is Pairing.Comparing) SideEffect { icons = pairing.icons }
    when (pairing) {
        Pairing.None, Pairing.Opening, is Pairing.Showing, is Pairing.ShowingCode -> {
            Waiting(R.string.connecting)
        }

        is Pairing.Comparing -> {
            Explanation(R.string.compare_text)
            CheckIcons(pairing.icons)
            MainButton(stringResource(R.string.icons_same), { answer.run { session.ask { it.answerIcons(true) } } })
            MainButton(
                stringResource(R.string.icons_different),
                { answer.run { session.ask { it.answerIcons(false) } } },
                isMain = false,
            )
        }

        Pairing.Finishing -> {
            if (icons.isNotEmpty()) CheckIcons(icons)
            Waiting(R.string.confirm_on_other)
        }

        Pairing.Done -> {
            LinkedDevices(other)
            Explanation(R.string.pairing_done)
            BackgroundNotice()
            MainButton(stringResource(R.string.finish), onDone)
        }

        is Pairing.Failed -> {
            FailureNotice(pairing.v1)
            MainButton(stringResource(R.string.retry), onRetry)
        }
    }
}

@Composable
private fun Waiting(
    @androidx.annotation.StringRes text: Int,
) {
    Column(Modifier.fillMaxWidth().padding(32.dp), Arrangement.spacedBy(20.dp), Alignment.CenterHorizontally) {
        CircularProgressIndicator(color = LocalPalette.current.accent)
        Explanation(text)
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
