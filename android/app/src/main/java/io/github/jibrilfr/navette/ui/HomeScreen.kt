package io.github.jibrilfr.navette.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.Delivery
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.Exchange
import io.github.jibrilfr.navette.core.LinkState
import io.github.jibrilfr.navette.core.Network
import io.github.jibrilfr.navette.core.Problem
import io.github.jibrilfr.navette.isOver
import io.github.jibrilfr.navette.platform.ShareTargets

@Composable
fun HomeScreen(
    network: Network,
    sent: Delivery?,
    last: Exchange?,
    actions: HomeActions,
    rights: Rights,
    modifier: Modifier = Modifier,
) {
    val palette = LocalPalette.current
    val isRemoved = Problem.REMOVED in network.problems
    Column(
        modifier.fillMaxSize().background(palette.background).verticalScroll(rememberScrollState()),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Header(network, actions.onSettings)
        Column(
            Modifier
                .offset(y = (-26).dp)
                .fillMaxWidth()
                .background(palette.background, RoundedCornerShape(topStart = 28.dp, topEnd = 28.dp))
                .padding(start = 16.dp, top = 22.dp, end = 16.dp)
                .windowInsetsPadding(WindowInsets.navigationBars),
            Arrangement.spacedBy(16.dp),
            Alignment.CenterHorizontally,
        ) {
            Column(Modifier.widthIn(max = 560.dp), Arrangement.spacedBy(16.dp)) {
                Problems(network, actions)
                // One thing to do at a time.
                if (network.problems.isEmpty()) HomeRight(rights, isLocal = network.relay == null)
                if (!isRemoved) Devices(network, actions)
                LinkRow(
                    stringResource(R.string.recent_exchanges),
                    R.drawable.ic_recent,
                    actions.onRecent,
                    detail = last?.awaited(),
                )
                if (!isRemoved) SendButtons(sent, network.devices.size > 1, actions)
            }
        }
    }
}

@Composable
private fun Problems(
    network: Network,
    actions: HomeActions,
) = shownProblems(network.problems).forEach { problem ->
    if (problem.isRemoval) {
        RemovalNotice(problem, actions.onJoinAgain, actions.onLeave)
    } else {
        Notice(stringResource(problem.message()), onClick = actions.onRecover.takeIf { problem == Problem.CONFLICT })
    }
}

/** Once this device was removed, nothing else matters. */
internal fun shownProblems(problems: List<Problem>): List<Problem> =
    if (Problem.REMOVED in problems) listOf(Problem.REMOVED) else problems

/** What the last thing that was sent still waits for. */
@Composable
private fun Exchange.awaited(): String? = if (delivery.isOver) null else delivery.read()

@Composable
private fun SendButtons(
    sent: Delivery?,
    canSend: Boolean,
    actions: HomeActions,
) {
    MainButton(
        sent?.read() ?: stringResource(R.string.send_clipboard),
        actions.onSendClipboard,
        // The button is the same for TalkBack: only what it says of the sending changes.
        Modifier.semantics { if (sent != null) liveRegion = LiveRegionMode.Polite },
        icon = if (sent == Delivery.Arrived) R.drawable.ic_check else R.drawable.ic_copy,
        isEnabled = canSend,
    )
    MainButton(
        stringResource(R.string.send_file),
        actions.onSendFile,
        icon = R.drawable.ic_file,
        isMain = false,
        isEnabled = canSend,
    )
}

@Composable
private fun Header(
    network: Network,
    onSettings: () -> Unit,
) {
    Box(Modifier.fillMaxWidth().heightIn(min = 268.dp)) {
        Sky(Modifier.matchParentSize())
        Column(Modifier.statusBarsPadding().padding(start = 24.dp, end = 8.dp, bottom = 46.dp)) {
            Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
                Text(
                    stringResource(R.string.app_name),
                    color = Color.White,
                    style = MaterialTheme.typography.titleLarge,
                )
                IconButton(onSettings, Modifier.size(48.dp)) {
                    Icon(painterResource(R.drawable.ic_settings), stringResource(R.string.settings), tint = Color.White)
                }
            }
            Spacer(Modifier.heightIn(min = 70.dp))
            Text(
                headline(network),
                Modifier.widthIn(max = 230.dp).semantics { heading() },
                Color.White,
                style = MaterialTheme.typography.headlineLarge,
            )
        }
    }
}

@Composable
private fun headline(network: Network): String {
    val others = network.devices.filterNot(Device::isThis)
    val connected = others.filter(Device::isConnected)
    return when {
        Problem.REMOVED in network.problems -> stringResource(R.string.headline_removed)
        others.isEmpty() -> stringResource(R.string.headline_alone)
        connected.size == 1 -> stringResource(R.string.headline_connected_to, connected.first().shownName())
        connected.isNotEmpty() -> pluralStringResource(R.plurals.connected_to, connected.size, connected.size)
        network.link == LinkState.Connecting -> stringResource(R.string.connecting)
        network.link is LinkState.Waiting -> stringResource(R.string.headline_offline)
        else -> stringResource(R.string.headline_nobody)
    }
}

@Composable
private fun Devices(
    network: Network,
    actions: HomeActions,
) {
    val palette = LocalPalette.current
    Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
        Text(
            stringResource(R.string.your_devices),
            Modifier.semantics { heading() },
            palette.ink,
            style = MaterialTheme.typography.titleMedium,
        )
        val way = if (network.relay == null) R.string.on_local_network else R.string.over_the_internet
        Text(stringResource(way), color = palette.soft, style = MaterialTheme.typography.bodySmall)
    }
    Frame {
        network.devices.forEach { device ->
            DeviceRow(device, { actions.onDevice(device) })
            HorizontalDivider(Modifier.padding(start = 76.dp), color = palette.line)
        }
        LinkRow(stringResource(R.string.add_device), R.drawable.ic_add, actions.onAdd)
    }
}

@Composable
fun DeviceRow(
    device: Device,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val palette = LocalPalette.current
    val isConnected = device.isConnected && !device.isThis
    Surface(onClick, modifier.fillMaxWidth(), color = Color.Transparent) {
        Row(
            Modifier.heightIn(min = 72.dp).padding(16.dp, 10.dp),
            Arrangement.spacedBy(14.dp),
            Alignment.CenterVertically,
        ) {
            IconTile(ShareTargets.icon(device.kind))
            Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                Text(device.shownName(), color = palette.ink, style = MaterialTheme.typography.labelLarge)
                Row(verticalAlignment = Alignment.CenterVertically) {
                    if (isConnected) {
                        Box(Modifier.size(9.dp).background(palette.connected, CircleShape))
                        Spacer(Modifier.width(7.dp))
                    }
                    Text(
                        device.status(LocalContext.current),
                        color = if (isConnected) palette.connected else palette.soft,
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
                clipboardLimit(device)?.let { text ->
                    Text(
                        stringResource(text),
                        color = palette.soft,
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
            }
            Icon(painterResource(R.drawable.ic_next), null, Modifier.size(20.dp), palette.soft)
        }
    }
}

/** What does not go through the clipboard of this device, if anything. */
@StringRes
internal fun clipboardLimit(device: Device): Int? =
    when {
        device.isThis || (device.receivesCopies && device.sendsCopies) -> null
        device.receivesCopies || device.sendsCopies -> R.string.clipboard_cut
        else -> R.string.clipboard_not_shared
    }
