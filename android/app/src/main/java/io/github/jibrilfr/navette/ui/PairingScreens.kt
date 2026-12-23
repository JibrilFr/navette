package io.github.jibrilfr.navette.ui

import android.Manifest
import android.app.Activity
import android.content.pm.PackageManager
import android.view.WindowManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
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
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.core.Pairing
import io.github.jibrilfr.navette.core.qrCode

/** Shows a code to another device, to add it. */
@Composable
fun InviteScreen(
    session: Session,
    pairing: Pairing,
    onDone: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val action = rememberAction()
    val start = { action.run { session.ask { it.invite(wordLanguage(context)) } } }
    LaunchedEffect(Unit) { if (pairing == Pairing.None) start() }
    Page(stringResource(R.string.add_device), onDone, modifier) {
        FailureNotice(action.failure)
        if (pairing is Pairing.Showing) {
            SecretWindow()
            Explanation(R.string.invite_text)
            QrCode(pairing.code)
            CopyButton(pairing.code, isSecret = true)
        } else if (pairing == Pairing.None && action.failure != null) {
            MainButton(stringResource(R.string.retry), start)
        } else {
            PairingSteps(session, pairing, start, onDone)
        }
    }
}

/** Joins the network of the device that shows a code. */
@Composable
fun JoinScreen(
    session: Session,
    pairing: Pairing,
    onBack: () -> Unit,
    onDone: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val action = rememberAction()
    var code by remember { mutableStateOf("") }
    var name by rememberSaveable { mutableStateOf(defaultName(context)) }
    var isScanning by rememberSaveable { mutableStateOf(false) }
    val permission =
        rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { isScanning = it }
    AskLocalNetwork(session)
    val join = { text: String ->
        isScanning = false
        action.run { session.ask { it.join(text, name, deviceKind(context)) } }
    }
    Page(stringResource(R.string.welcome_join), onBack, modifier) {
        if (pairing != Pairing.None) {
            PairingSteps(session, pairing, { action.run { session.ask { it.closePairing() } } }, onDone)
            return@Page
        }
        Explanation(R.string.join_text)
        NameField(name, { name = it })
        if (isScanning) {
            Scanner(join, Modifier.fillMaxWidth().aspectRatio(1f).clip(RoundedCornerShape(24.dp)))
        } else {
            MainButton(
                stringResource(R.string.scan),
                {
                    val camera = Manifest.permission.CAMERA
                    val state = ContextCompat.checkSelfPermission(context, camera)
                    if (state == PackageManager.PERMISSION_GRANTED) isScanning = true else permission.launch(camera)
                },
                isEnabled = name.isNotBlank(),
                isBusy = action.isRunning,
            )
        }
        OutlinedTextField(
            code,
            { code = it },
            Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.code_field)) },
            singleLine = true,
            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false),
        )
        FailureNotice(action.failure)
        MainButton(
            stringResource(R.string.join_button),
            { join(code) },
            isMain = false,
            isEnabled = code.isNotBlank() && name.isNotBlank(),
            isBusy = action.isRunning,
        )
    }
}

/** What both devices show once the code was read. */
@Composable
private fun PairingSteps(
    session: Session,
    pairing: Pairing,
    onRetry: () -> Unit,
    onDone: () -> Unit,
) {
    val answer = rememberAction()
    when (pairing) {
        Pairing.None, Pairing.Opening, is Pairing.Showing -> {
            Waiting(R.string.connecting)
        }

        is Pairing.Comparing -> {
            Explanation(R.string.compare_text)
            Frame {
                Column(
                    Modifier.fillMaxWidth().padding(24.dp),
                    Arrangement.spacedBy(12.dp),
                    Alignment.CenterHorizontally,
                ) {
                    pairing.words.forEach { Text(it, style = MaterialTheme.typography.headlineSmall) }
                }
            }
            MainButton(stringResource(R.string.words_same), { answer.run { session.ask { it.answerWords(true) } } })
            MainButton(
                stringResource(R.string.words_different),
                { answer.run { session.ask { it.answerWords(false) } } },
                isMain = false,
            )
        }

        Pairing.Finishing -> {
            Waiting(R.string.confirm_on_other)
        }

        Pairing.Done -> {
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
        CircularProgressIndicator()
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
