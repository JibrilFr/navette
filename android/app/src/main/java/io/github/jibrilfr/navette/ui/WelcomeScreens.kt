package io.github.jibrilfr.navette.ui

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.os.Build
import android.provider.Settings
import android.widget.Toast
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.retain.retain
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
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
import io.github.jibrilfr.navette.core.ExchangeContent
import io.github.jibrilfr.navette.core.Network
import io.github.jibrilfr.navette.platform.Clipboard
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import java.security.SecureRandom

private const val TABLET_WIDTH = 600

/** The first screen: a new network, or one that exists. [content] comes over the rest. */
@Composable
fun WelcomeScreen(
    onCreate: () -> Unit,
    onJoin: () -> Unit,
    onRecover: () -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit = {},
) {
    SkyPage(stringResource(R.string.welcome_title), modifier, banner = content) {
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

/** Takes a network back with its words, and chooses the devices to keep. [network] is the one it has, if any. */
@Composable
fun RecoverScreen(
    session: Session,
    network: Network?,
    onBack: () -> Unit,
    onDone: (isNamed: Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val action = rememberAction()
    var relay by rememberSaveable { mutableStateOf("") }
    // They survive a turn of the screen, but are never written anywhere.
    var words by retain { mutableStateOf("") }
    val own = network?.devices?.find(Device::isThis)
    var devices by retain { mutableStateOf<List<Device>?>(null) }
    val kept = retain { mutableStateListOf<String>() }
    Page(stringResource(R.string.recover_title), onBack, modifier) {
        val found = devices
        if (found == null) {
            SecretWindow()
            Explanation(R.string.recover_text)
            AddressField(relay, { relay = it })
            Field(
                words,
                { words = it },
                R.string.recovery_words,
                keyboard = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Password),
                minLines = 3,
            )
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
                isEnabled = relay.isNotBlank() && words.isNotBlank(),
                isBusy = action.isRunning,
            )
        } else {
            Explanation(R.string.recover_choose)
            Frame {
                found.filterNot(Device::isThis).forEach { device ->
                    CheckRow(
                        device.shownName(),
                        device.id in kept,
                        { if (it) kept += device.id else kept -= device.id },
                    )
                }
            }
            FailureNotice(action.failure)
            MainButton(
                stringResource(R.string.recover_button),
                {
                    action.run {
                        val name = own?.name?.takeIf(String::isNotBlank) ?: defaultName(context)
                        session.ask { it.finishRecovery(kept.toList(), name, deviceKind(context)) }
                        // The next screen is about it.
                        session.shown.first { it.state?.network != null }
                        onDone(own != null)
                    }
                },
                isBusy = action.isRunning,
            )
        }
    }
}

internal fun openPage(
    context: Context,
    address: String,
) {
    try {
        context.startActivity(Intent(Intent.ACTION_VIEW, address.toUri()))
    } catch (_: ActivityNotFoundException) {
        Toast.makeText(context, address, Toast.LENGTH_LONG).show()
    }
}

@Composable
internal fun Step(
    @androidx.annotation.StringRes text: Int,
) {
    Text(stringResource(text), Modifier.padding(top = 8.dp), style = MaterialTheme.typography.titleSmall)
}

@Composable
internal fun AddressField(
    value: String,
    onChange: (String) -> Unit,
) {
    val keyboard = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Uri)
    Field(value, onChange, R.string.relay_address, keyboard = keyboard)
}

@Composable
fun NameField(
    value: String,
    onChange: (String) -> Unit,
    modifier: Modifier = Modifier,
) = Field(value, onChange, R.string.device_name, modifier)

/** Copies a text. A secret one is hidden in the preview of the clipboard. */
@Composable
fun CopyButton(
    text: String,
    modifier: Modifier = Modifier,
    isSecret: Boolean = false,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var isCopied by remember { mutableStateOf(false) }
    MainButton(
        stringResource(if (isCopied) R.string.copied else R.string.copy),
        {
            scope.launch {
                isCopied = Clipboard.put(context, ExchangeContent.Text(text), isOneTime = false, isSensitive = isSecret)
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
