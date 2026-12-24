package io.github.jibrilfr.navette.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.updates.AppUpdates
import io.github.jibrilfr.navette.updates.Step
import io.github.jibrilfr.navette.updates.UpdateInstallation
import io.github.jibrilfr.navette.updates.Updates

/** Says that there is a new version, and installs it. It is not there otherwise. */
@Composable
fun UpdateBanner(
    updates: AppUpdates,
    modifier: Modifier = Modifier,
) {
    val news by updates.updates.collectAsStateWithLifecycle()
    if (!news.isAnnounced) return
    val palette = LocalPalette.current
    val step = news.step
    val isMoving = step.isBusy
    Surface(
        modifier.widthIn(max = 560.dp).fillMaxWidth(),
        RoundedCornerShape(18.dp),
        color = palette.surface,
        contentColor = palette.ink,
    ) {
        Column(Modifier.padding(start = 16.dp, top = 4.dp, end = 4.dp, bottom = 4.dp)) {
            Row(Modifier.heightIn(min = 48.dp)) {
                // The button goes below when there is not enough room.
                FlowRow(
                    Modifier.weight(1f).padding(end = if (isMoving) 12.dp else 0.dp),
                    Arrangement.SpaceBetween,
                    itemVerticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        textOf(news),
                        // The percentage would be read without end.
                        Modifier
                            .heightIn(min = 48.dp)
                            .wrapContentHeight()
                            .padding(top = 6.dp, end = 8.dp, bottom = 6.dp)
                            .semantics { if (!isMoving) liveRegion = LiveRegionMode.Polite },
                        color = if (step is Step.Failed) palette.problem else palette.ink,
                        style = MaterialTheme.typography.bodyMedium,
                    )
                    Choice(step, updates.installation)
                }
                if (!isMoving) {
                    IconButton(updates::close, Modifier.size(48.dp)) {
                        Icon(painterResource(R.drawable.ic_close), stringResource(R.string.close), Modifier.size(20.dp))
                    }
                }
            }
            if (step is Step.Downloading) {
                LinearProgressIndicator(
                    { step.percent / WHOLE },
                    Modifier.fillMaxWidth().padding(end = 12.dp, bottom = 12.dp),
                    palette.accent,
                    palette.hollow,
                    drawStopIndicator = {},
                )
            }
        }
    }
}

@Composable
private fun textOf(news: Updates): String =
    when (val step = news.step) {
        Step.Ready -> stringResource(R.string.update_available, news.found?.version.orEmpty())
        Step.NeedsRight -> stringResource(R.string.update_right)
        is Step.Downloading -> stringResource(R.string.update_downloading, step.percent)
        Step.Installing -> stringResource(R.string.update_installing)
        is Step.Failed -> stringResource(step.failure?.updateMessage() ?: R.string.update_refused)
    }

@Composable
private fun Choice(
    step: Step,
    installation: UpdateInstallation,
) {
    val (text, onClick) =
        when (step) {
            Step.Ready -> R.string.update to installation::start
            Step.NeedsRight -> R.string.allow to installation::allow
            is Step.Downloading -> R.string.cancel to installation::cancel
            Step.Installing -> return
            is Step.Failed -> R.string.retry to installation::start
        }
    TextButton(onClick, Modifier.heightIn(min = 48.dp), contentPadding = PaddingValues(0.dp)) {
        Text(
            stringResource(text),
            color = LocalPalette.current.ink,
            style = MaterialTheme.typography.labelLarge,
        )
    }
}

private const val WHOLE = 100f
