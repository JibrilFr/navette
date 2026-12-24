package io.github.jibrilfr.navette.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.platform.ShareTargets

/** One device: its name, its clipboard, and how to remove it. */
@Composable
fun DeviceScreen(
    session: Session,
    device: Device,
    own: Device,
    passage: Passage,
    onBack: () -> Unit,
    onSendFile: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val action = rememberAction()
    var name by rememberSaveable(device.name) { mutableStateOf(device.name) }
    var isRemoving by remember { mutableStateOf(false) }
    Page(device.shownName(), onBack, modifier, { DeviceHeading(device, passage) }) {
        NameField(name, { name = it })
        if (name.trim() != device.name) {
            MainButton(
                stringResource(R.string.rename),
                { action.run { session.ask { it.rename(device.id, name) } } },
                isEnabled = name.isNotBlank(),
                isBusy = action.isRunning,
            )
        }
        FailureNotice(action.failure)
        if (!device.isThis) {
            MainButton(stringResource(R.string.send_file), onSendFile, icon = R.drawable.ic_file)
            Frame {
                SwitchRow(R.string.receives_copies, R.string.receives_copies_detail, device.receivesCopies, { isOn ->
                    action.run { session.ask { it.shareClipboard(own.id, device.id, isOn) } }
                })
                HorizontalDivider(color = LocalPalette.current.line)
                SwitchRow(R.string.sends_copies, R.string.sends_copies_detail, device.sendsCopies, { isOn ->
                    action.run { session.ask { it.shareClipboard(device.id, own.id, isOn) } }
                })
            }
            MainButton(
                stringResource(R.string.remove_device),
                { isRemoving = true },
                icon = R.drawable.ic_delete,
                isMain = false,
            )
        }
    }
    if (isRemoving) {
        Confirmation(
            stringResource(R.string.remove_title, device.shownName()),
            stringResource(R.string.remove_text),
            stringResource(R.string.remove),
            { isRemoving = false },
            {
                action.run {
                    session.ask { it.remove(device.id) }
                    onBack()
                }
            },
        )
    }
}

/** It comes from its row of the home screen. */
@Composable
private fun DeviceHeading(
    device: Device,
    passage: Passage,
) = Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
    IconTile(ShareTargets.icon(device.kind), Modifier.same(passage, iconKey(device)))
    Column(Modifier.weight(1f)) {
        PageTitle(device.shownName())
        Text(
            device.status(LocalContext.current),
            color = LocalPalette.current.soft,
            style = MaterialTheme.typography.bodyMedium,
        )
    }
}

@Composable
fun SwitchRow(
    @androidx.annotation.StringRes title: Int,
    @androidx.annotation.StringRes detail: Int,
    isOn: Boolean,
    onChange: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier
            .toggleable(isOn, role = Role.Switch, onValueChange = onChange)
            .fillMaxWidth()
            .heightIn(min = 72.dp)
            .padding(16.dp, 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f).padding(end = 12.dp)) {
            Text(stringResource(title), style = MaterialTheme.typography.titleSmall)
            Text(
                stringResource(detail),
                color = LocalPalette.current.soft,
                style = MaterialTheme.typography.bodySmall,
            )
        }
        Switch(isOn, null)
    }
}

@Composable
fun Confirmation(
    title: String,
    text: String,
    confirm: String,
    onDismiss: () -> Unit,
    onConfirm: () -> Unit,
    modifier: Modifier = Modifier,
    isDangerous: Boolean = true,
) {
    val palette = LocalPalette.current
    AlertDialog(
        onDismiss,
        {
            TextButton({
                onDismiss()
                onConfirm()
            }) { Text(confirm, color = if (isDangerous) palette.problem else palette.ink) }
        },
        modifier,
        { TextButton(onDismiss) { Text(stringResource(R.string.cancel), color = palette.ink) } },
        title = { Text(title) },
        text = { Text(text) },
        containerColor = palette.surface,
    )
}
