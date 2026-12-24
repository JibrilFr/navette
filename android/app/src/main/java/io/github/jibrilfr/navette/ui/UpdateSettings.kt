package io.github.jibrilfr.navette.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.updates.AppUpdates
import io.github.jibrilfr.navette.updates.Check

/** Whether Navette looks for new versions, and a way to look now. */
@Composable
internal fun UpdateSettings(updates: AppUpdates) {
    val news by updates.updates.collectAsStateWithLifecycle()
    val answer =
        when (val check = news.check) {
            Check.None -> null
            Check.Running -> R.string.checking
            Check.UpToDate -> R.string.up_to_date
            is Check.Failed -> check.failure.updateMessage()
        }
    Frame {
        SwitchRow(
            R.string.look_for_updates,
            R.string.look_for_updates_detail,
            news.isAutomatic,
            onChange = updates.search::setAutomatic,
        )
        LinkRow(
            stringResource(R.string.check_now),
            R.drawable.ic_download,
            { if (news.check != Check.Running) updates.search.checkNow() },
            Modifier.semantics { liveRegion = LiveRegionMode.Polite },
            detail = answer?.let { stringResource(it) },
        )
    }
    // What was found is said where the person looks.
    UpdateBanner(updates)
}
