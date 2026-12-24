package io.github.jibrilfr.navette.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.Transfer

/** The large files that are on their way, in both directions. */
@Composable
fun TransferCards(
    transfers: List<Transfer>,
    onCancel: (Transfer) -> Unit,
    modifier: Modifier = Modifier,
) {
    // What just ended stays in place while the frame closes.
    val shown = rememberWhile(transfers.isNotEmpty(), transfers)
    AnimatedVisibility(
        transfers.isNotEmpty(),
        modifier,
        enter = expandVertically() + fadeIn(),
        exit = shrinkVertically() + fadeOut(),
    ) {
        Frame {
            shown.forEachIndexed { at, transfer ->
                if (at > 0) HorizontalDivider(color = LocalPalette.current.line)
                TransferRow(transfer, { onCancel(transfer) })
            }
        }
    }
}

@Composable
private fun TransferRow(
    transfer: Transfer,
    onCancel: () -> Unit,
) {
    val palette = LocalPalette.current
    val context = LocalContext.current
    Row(
        Modifier.fillMaxWidth().padding(16.dp, 12.dp),
        Arrangement.spacedBy(14.dp),
    ) {
        IconTile(R.drawable.ic_file)
        Column(Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(
                        transfer.name,
                        color = palette.ink,
                        overflow = TextOverflow.MiddleEllipsis,
                        maxLines = 1,
                        style = MaterialTheme.typography.titleSmall,
                    )
                    Text(transfer.way(context), color = palette.soft, style = MaterialTheme.typography.bodySmall)
                }
                if (transfer.canStop) CancelButton(transfer.name, onCancel)
            }
            Progress(transfer.progress, Modifier.fillMaxWidth().padding(vertical = 8.dp))
            Text(transfer.detail(context), color = palette.soft, style = MaterialTheme.typography.bodySmall)
        }
    }
}

@Composable
private fun CancelButton(
    name: String,
    onClick: () -> Unit,
) {
    val description = stringResource(R.string.cancel_this, name)
    TextButton(onClick, Modifier.heightIn(min = 48.dp).semantics { contentDescription = description }) {
        Text(
            stringResource(R.string.cancel),
            color = LocalPalette.current.ink,
            style = MaterialTheme.typography.labelLarge,
        )
    }
}

@Composable
private fun Progress(
    progress: Float?,
    modifier: Modifier = Modifier,
) {
    val palette = LocalPalette.current
    if (progress == null) {
        LinearProgressIndicator(modifier, palette.accent, palette.hollow)
    } else {
        LinearProgressIndicator({ progress }, modifier, palette.accent, palette.hollow)
    }
}
