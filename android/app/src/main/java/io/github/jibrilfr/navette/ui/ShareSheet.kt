package io.github.jibrilfr.navette.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.platform.Unsent

/** What appears over the app that shares something. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ShareSheet(
    sharing: Sharing,
    onChoose: (List<Device>) -> Unit,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
) {
    ModalBottomSheet(onClose, modifier, containerColor = LocalPalette.current.background) {
        Column(
            Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(20.dp, 0.dp, 20.dp, 20.dp)
                .navigationBarsPadding(),
            Arrangement.spacedBy(16.dp),
            Alignment.CenterHorizontally,
        ) {
            when (sharing) {
                is Sharing.Choosing -> {
                    Choices(sharing.devices, sharing.text, onChoose)
                }

                Sharing.Sending -> {
                    Text(stringResource(R.string.sending), style = MaterialTheme.typography.titleMedium)
                    CircularProgressIndicator(color = LocalPalette.current.accent)
                }

                is Sharing.Failed -> {
                    UnsentFiles(sharing.files)
                    MainButton(stringResource(R.string.close), onClose, isMain = false)
                }
            }
        }
    }
}

@Composable
private fun Choices(
    devices: List<Device>,
    text: String?,
    onChoose: (List<Device>) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(16.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Text(stringResource(R.string.send_to_which), style = MaterialTheme.typography.titleMedium)
        if (text != null) {
            Text(
                text,
                Modifier.fillMaxWidth(),
                color = LocalPalette.current.soft,
                overflow = TextOverflow.Ellipsis,
                maxLines = 3,
                style = MaterialTheme.typography.bodyMedium,
            )
        }
        Frame {
            if (devices.size > 1) {
                LinkRow(stringResource(R.string.all_devices), R.drawable.ic_stat_navette, { onChoose(devices) })
            }
            devices.forEach { device -> DeviceRow(device, { onChoose(listOf(device)) }) }
        }
    }
}

/** Each file that did not leave, for which device, and why. */
@Composable
private fun UnsentFiles(files: List<Unsent>) {
    val resources = LocalResources.current
    files.forEach { file ->
        Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(4.dp)) {
            Text(
                stringResource(R.string.file_not_sent, file.name, resources.names(file.devices)),
                color = LocalPalette.current.problem,
                style = MaterialTheme.typography.titleSmall,
            )
            Explanation(file.reason)
        }
    }
}
