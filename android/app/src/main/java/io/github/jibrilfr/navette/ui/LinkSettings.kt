package io.github.jibrilfr.navette.ui

import androidx.compose.material3.HorizontalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.LifecycleResumeEffect
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.platform.LinkChoice

/** Whether shared links open by themselves, and what Android wants for that. */
@Composable
internal fun LinkSettings() {
    val context = LocalContext.current
    val choice = remember(context) { LinkChoice(context) }
    var isOn by remember { mutableStateOf(choice.isOn) }
    var isMissing by remember { mutableStateOf(false) }
    LifecycleResumeEffect(choice) {
        // The person comes back from the settings of Android.
        isMissing = choice.canAsk && !choice.isAllowed
        onPauseOrDispose {}
    }
    Frame {
        SwitchRow(R.string.open_links, R.string.open_links_detail, isOn, {
            choice.isOn = it
            isOn = it
        })
        if (isOn && isMissing) {
            HorizontalDivider(color = LocalPalette.current.line)
            LinkRow(
                stringResource(R.string.links_right_title),
                R.drawable.ic_settings,
                choice::openSettings,
                detail = stringResource(R.string.links_right),
            )
        }
    }
}
