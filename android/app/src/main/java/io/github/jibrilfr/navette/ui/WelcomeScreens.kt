package io.github.jibrilfr.navette.ui

import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.os.Build
import android.provider.Settings
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.core.content.edit
import androidx.core.net.toUri
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.DeviceKind
import kotlinx.coroutines.launch
import java.security.SecureRandom

private const val DEPLOY_URL =
    "https://deploy.workers.cloudflare.com/?url=https://github.com/JibrilFr/navette/tree/main/server"
private const val TABLET_WIDTH = 600
private const val SETUP_CODE_LETTERS = 20
private const val SETUP_CODE_GROUP = 4

/** The first screen: a new network, or one that exists. */
@Composable
fun WelcomeScreen(
    onCreate: () -> Unit,
    onJoin: () -> Unit,
    onRecover: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Page(stringResource(R.string.welcome_title), null, modifier) {
        Explanation(R.string.welcome_text)
        Frame {
            LinkRow(
                stringResource(R.string.welcome_create),
                R.drawable.ic_add,
                onCreate,
                detail = stringResource(R.string.welcome_create_detail),
            )
            LinkRow(
                stringResource(R.string.welcome_join),
                R.drawable.ic_phone,
                onJoin,
                detail = stringResource(R.string.welcome_join_detail),
            )
            LinkRow(
                stringResource(R.string.welcome_recover),
                R.drawable.ic_recent,
                onRecover,
                detail = stringResource(R.string.welcome_recover_detail),
            )
        }
    }
}

/** Deploys a relay, then creates the network. */
@Composable
fun CreateScreen(
    session: Session,
    onBack: () -> Unit,
    onCreate: (relay: String, words: String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val action = rememberAction()
    // Kept until the relay accepts it: the person may close the app while the relay is deployed.
    val kept = remember { context.getSharedPreferences("setup", Context.MODE_PRIVATE) }
    var code by rememberSaveable {
        mutableStateOf(kept.getString("code", null) ?: newSetupCode().also { kept.edit { putString("code", it) } })
    }
    var relay by rememberSaveable { mutableStateOf("") }
    var name by rememberSaveable { mutableStateOf(defaultName(context)) }
    Page(stringResource(R.string.create_title), onBack, modifier) {
        Explanation(R.string.create_text)
        Step(R.string.create_step_code)
        OutlinedTextField(
            code,
            {
                code = it
                kept.edit { putString("code", it) }
            },
            Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.setup_code)) },
            singleLine = true,
            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Ascii),
        )
        CopyButton(code, isSecret = true)
        Step(R.string.create_step_deploy)
        MainButton(
            stringResource(R.string.open_cloudflare),
            { context.startActivity(Intent(Intent.ACTION_VIEW, DEPLOY_URL.toUri())) },
            isMain = false,
        )
        Step(R.string.create_step_address)
        AddressField(relay, { relay = it })
        NameField(name, { name = it })
        FailureNotice(action.failure)
        MainButton(
            stringResource(R.string.create_button),
            {
                action.run {
                    val language = wordLanguage(context)
                    val words = session.ask { it.create(relay, code, name, deviceKind(context), language) }
                    kept.edit { clear() }
                    onCreate(relay, words)
                }
            },
            isEnabled = relay.isNotBlank() && name.isNotBlank(),
            isBusy = action.isRunning,
        )
    }
}

/** Takes a network back with its words, and chooses the devices to keep. */
@Composable
fun RecoverScreen(
    session: Session,
    onBack: () -> Unit,
    onDone: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val action = rememberAction()
    var relay by rememberSaveable { mutableStateOf("") }
    var words by remember { mutableStateOf("") }
    var name by rememberSaveable { mutableStateOf(defaultName(context)) }
    var devices by remember { mutableStateOf<List<Device>?>(null) }
    val kept = remember { mutableStateListOf<String>() }
    Page(stringResource(R.string.recover_title), onBack, modifier) {
        val found = devices
        if (found == null) {
            SecretWindow()
            Explanation(R.string.recover_text)
            AddressField(relay, { relay = it })
            OutlinedTextField(
                words,
                { words = it },
                Modifier.fillMaxWidth(),
                label = { Text(stringResource(R.string.recovery_words)) },
                minLines = 3,
                keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Password),
            )
            NameField(name, { name = it })
            FailureNotice(action.failure)
            MainButton(
                stringResource(R.string.next),
                {
                    action.run {
                        val list = session.ask { it.startRecovery(relay, words) }
                        words = ""
                        devices = list
                    }
                },
                isEnabled = relay.isNotBlank() && words.isNotBlank() && name.isNotBlank(),
                isBusy = action.isRunning,
            )
        } else {
            Explanation(R.string.recover_choose)
            Frame {
                found.filterNot(Device::isThis).forEach { device ->
                    Row(Modifier.heightIn(min = 60.dp).padding(8.dp), verticalAlignment = Alignment.CenterVertically) {
                        Checkbox(device.id in kept, { if (it) kept += device.id else kept -= device.id })
                        Text(device.shownName(), style = MaterialTheme.typography.titleSmall)
                    }
                }
            }
            FailureNotice(action.failure)
            MainButton(
                stringResource(R.string.recover_button),
                {
                    action.run {
                        session.ask { it.finishRecovery(kept.toList(), name, deviceKind(context)) }
                        onDone()
                    }
                },
                isBusy = action.isRunning,
            )
        }
    }
}

@Composable
private fun Step(
    @androidx.annotation.StringRes text: Int,
) {
    Text(stringResource(text), Modifier.padding(top = 8.dp), style = MaterialTheme.typography.titleSmall)
}

@Composable
private fun AddressField(
    value: String,
    onChange: (String) -> Unit,
) {
    OutlinedTextField(
        value,
        onChange,
        Modifier.fillMaxWidth(),
        label = { Text(stringResource(R.string.relay_address)) },
        singleLine = true,
        keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Uri),
    )
}

@Composable
fun NameField(
    value: String,
    onChange: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    OutlinedTextField(
        value,
        onChange,
        modifier.fillMaxWidth(),
        label = { Text(stringResource(R.string.device_name)) },
        singleLine = true,
    )
}

/** Copies a text. A secret one is hidden in the preview of the clipboard, and is never sent by Navette. */
@Composable
fun CopyButton(
    text: String,
    modifier: Modifier = Modifier,
    isSecret: Boolean = false,
) {
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    var isCopied by remember { mutableStateOf(false) }
    MainButton(
        stringResource(if (isCopied) R.string.copied else R.string.copy),
        {
            scope.launch {
                val clip = ClipData.newPlainText("", text)
                if (isSecret) {
                    clip.description.extras =
                        android.os.PersistableBundle().apply {
                            putBoolean("android.content.extra.IS_SENSITIVE", true)
                        }
                }
                clipboard.setClipEntry(ClipEntry(clip))
                isCopied = true
            }
        },
        modifier,
        icon = if (isCopied) R.drawable.ic_check else R.drawable.ic_copy,
        isMain = false,
    )
}

/** The name the person gave to the phone, or its model. */
fun defaultName(context: Context): String =
    Settings.Global.getString(context.contentResolver, Settings.Global.DEVICE_NAME)?.takeIf(String::isNotBlank)
        ?: Build.MODEL

fun deviceKind(context: Context): DeviceKind =
    if (context.resources.configuration.smallestScreenWidthDp >= TABLET_WIDTH) DeviceKind.TABLET else DeviceKind.PHONE

/** Without letters that look alike, as it may be typed on a computer. */
private fun newSetupCode(): String {
    val letters = "abcdefghjkmnpqrstuvwxyz23456789"
    val random = SecureRandom()
    val code = List(SETUP_CODE_LETTERS) { letters[random.nextInt(letters.length)] }
    return code.chunked(SETUP_CODE_GROUP).joinToString("-") { it.joinToString("") }
}
