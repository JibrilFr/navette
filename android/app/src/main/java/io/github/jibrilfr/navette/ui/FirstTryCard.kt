package io.github.jibrilfr.navette.ui

import android.os.Build
import androidx.annotation.DrawableRes
import androidx.compose.animation.AnimatedContent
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
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.Exchange
import io.github.jibrilfr.navette.platform.SendTile
import kotlinx.coroutines.delay
import kotlin.time.Duration.Companion.seconds

/** [last] is what was sent or received last. [onArrive] is called once, for the first thing that arrives. */
@Composable
fun FirstTryCard(
    firstTry: FirstTry,
    last: Exchange?,
    onArrive: (Exchange) -> Unit,
    modifier: Modifier = Modifier,
) {
    val arrived = arrived(last)
    val tell by rememberUpdatedState(onArrive)
    var isDone by remember { mutableStateOf(false) }
    LaunchedEffect(arrived?.id) {
        if (arrived == null || !firstTry.isPending) return@LaunchedEffect
        isDone = true
        firstTry.end()
        tell(arrived)
        delay(READ)
        isDone = false
    }
    // What leaves is still drawn while it does.
    var wasDone by remember { mutableStateOf(false) }
    if (firstTry.isPending || isDone) wasDone = isDone
    AnimatedVisibility(
        firstTry.isPending || isDone,
        modifier,
        enter = expandVertically() + fadeIn(),
        exit = shrinkVertically() + fadeOut(),
    ) {
        Frame { AnimatedContent(wasDone) { if (it) Success() else Ways(firstTry::end) } }
    }
}

@Composable
private fun Ways(onClose: () -> Unit) {
    val palette = LocalPalette.current
    Column(Modifier.padding(start = 16.dp, top = 4.dp, end = 4.dp, bottom = 12.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                stringResource(R.string.try_title),
                Modifier.weight(1f).semantics { heading() },
                style = MaterialTheme.typography.titleSmall,
            )
            IconButton(onClose, Modifier.size(48.dp)) {
                Icon(painterResource(R.drawable.ic_close), stringResource(R.string.close), Modifier.size(20.dp))
            }
        }
        Text(
            stringResource(R.string.try_text),
            Modifier.padding(end = 12.dp, bottom = 6.dp),
            palette.soft,
            style = MaterialTheme.typography.bodyMedium,
        )
        Way(R.drawable.ic_copy, stringResource(R.string.try_button))
        Way(R.drawable.ic_stat_navette, stringResource(R.string.try_tile)) { AddTile() }
        Way(R.drawable.ic_select, stringResource(R.string.try_menu))
    }
}

@Composable
private fun Way(
    @DrawableRes icon: Int,
    text: String,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit = {},
) = Row(
    modifier.fillMaxWidth().heightIn(min = 40.dp).padding(vertical = 4.dp),
    Arrangement.spacedBy(12.dp),
    Alignment.CenterVertically,
) {
    Icon(painterResource(icon), null, Modifier.size(20.dp))
    Text(text, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
    content()
}

/** The person would otherwise have to look for the tile in the settings of the phone. */
@Composable
private fun AddTile() {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
    val context = LocalContext.current
    val description = stringResource(R.string.try_tile_describe)
    var isThere by rememberSaveable { mutableStateOf(false) }
    if (isThere) return
    TextButton(
        { SendTile.offer(context) { isThere = true } },
        Modifier.heightIn(min = 48.dp).semantics { contentDescription = description },
    ) {
        Text(
            stringResource(R.string.try_tile_add),
            color = LocalPalette.current.ink,
            style = MaterialTheme.typography.labelLarge,
        )
    }
}

@Composable
private fun Success() =
    Row(
        Modifier.fillMaxWidth().padding(16.dp).semantics { liveRegion = LiveRegionMode.Polite },
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Icon(painterResource(R.drawable.ic_check), null, Modifier.size(20.dp), LocalPalette.current.connected)
        Text(stringResource(R.string.try_done), style = MaterialTheme.typography.bodyMedium)
    }

private val READ = 6.seconds
