package io.github.jibrilfr.navette.ui

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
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
import io.github.jibrilfr.navette.core.LinkState
import io.github.jibrilfr.navette.core.Network
import io.github.jibrilfr.navette.core.Problem
import io.github.jibrilfr.navette.platform.ShareTargets

/** [content] comes last, once there is something to send to. */
@Composable
fun HomeScreen(
    view: HomeView,
    actions: HomeActions,
    rights: Rights,
    shuttle: Shuttle,
    passage: Passage,
    modifier: Modifier = Modifier,
    banner: @Composable () -> Unit = {},
    content: @Composable () -> Unit = {},
) {
    val network = view.network
    val isRemoved = Problem.REMOVED in network.problems
    SkyPage(headline(network), modifier, flameOf(network), shuttle, {
        IconButton(actions.onSettings, Modifier.size(48.dp)) {
            Icon(painterResource(R.drawable.ic_settings), stringResource(R.string.settings), tint = Color.White)
        }
    }, banner) {
        Problems(network, actions)
        // One thing to do at a time.
        if (network.problems.isEmpty()) {
            HomeRight(rights, isLocal = network.relay == null) {
                if (view.isRelayOld) RelayNotice(actions)
            }
        }
        TransferCards(view.transfers, actions.onCancel)
        if (!isRemoved) Devices(network, actions, passage)
        RecentRow(view.last, actions.onRecent)
        if (!isRemoved) {
            SendButtons(view, actions)
            content()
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

@Composable
private fun SendButtons(
    view: HomeView,
    actions: HomeActions,
) {
    val canSend = view.network.devices.size > 1
    SendButton(
        R.string.send_clipboard,
        R.drawable.ic_copy,
        view.clipboard,
        actions.onSendClipboard,
        isEnabled = canSend,
    )
    SendButton(R.string.send_file, R.drawable.ic_file, view.files, actions.onSendFile, false, canSend)
}

/** For a moment, it says how far what it sent went. It can be used again meanwhile. */
@Composable
private fun SendButton(
    @StringRes text: Int,
    @DrawableRes icon: Int,
    sent: Delivery?,
    onClick: () -> Unit,
    isMain: Boolean = true,
    isEnabled: Boolean = true,
) = MainButton(
    sent?.read() ?: stringResource(text),
    onClick,
    Modifier.semantics { if (sent != null) liveRegion = LiveRegionMode.Polite },
    icon = if (sent == Delivery.Arrived) R.drawable.ic_check else icon,
    isMain = isMain,
    isEnabled = isEnabled,
)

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
    passage: Passage,
) {
    val palette = LocalPalette.current
    Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
        Text(
            stringResource(R.string.your_devices),
            Modifier.semantics { heading() },
            palette.ink,
            style = MaterialTheme.typography.titleMedium,
        )
        wayOf(network)?.let { way ->
            Text(stringResource(way), color = palette.soft, style = MaterialTheme.typography.bodySmall)
        }
    }
    Frame {
        network.devices.forEach { device ->
            DeviceRow(device, { actions.onDevice(device) }, passage = passage)
            HorizontalDivider(Modifier.padding(start = 76.dp), color = palette.line)
        }
        LinkRow(stringResource(R.string.add_device), R.drawable.ic_add, actions.onAdd)
    }
}

/** How the devices reach each other now. Without a connection to the relay, nothing goes over the Internet. */
@StringRes
internal fun wayOf(network: Network): Int? =
    when {
        network.relay == null -> R.string.on_local_network
        network.link == LinkState.Connected -> R.string.over_the_internet
        else -> null
    }

@Composable
fun DeviceRow(
    device: Device,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    passage: Passage? = null,
) {
    val palette = LocalPalette.current
    val isConnected = device.isConnected && !device.isThis
    Surface(onClick, modifier.fillMaxWidth(), color = Color.Transparent) {
        Row(
            Modifier.heightIn(min = 72.dp).padding(16.dp, 10.dp),
            Arrangement.spacedBy(14.dp),
            Alignment.CenterVertically,
        ) {
            IconTile(ShareTargets.icon(device.kind), passage?.let { Modifier.same(it, iconKey(device)) } ?: Modifier)
            Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                Text(
                    device.shownName(),
                    color = palette.ink,
                    style = MaterialTheme.typography.labelLarge,
                )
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

/** What a device keeps from the home screen to its own. */
internal fun iconKey(device: Device) = "icon-${device.id}"

/** What does not go through the clipboard of this device, if anything. */
@StringRes
internal fun clipboardLimit(device: Device): Int? =
    when {
        device.isThis || (device.receivesCopies && device.sendsCopies) -> null
        device.receivesCopies || device.sendsCopies -> R.string.clipboard_cut
        else -> R.string.clipboard_not_shared
    }
