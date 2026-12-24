package io.github.jibrilfr.navette.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.Session

/** The storage cannot be read. It is tried again each time the app is opened. */
@Composable
internal fun BrokenScreen(
    session: Session,
    modifier: Modifier = Modifier,
) {
    val action = rememberAction()
    var isAsking by remember { mutableStateOf(false) }
    Page(stringResource(R.string.app_name), null, modifier) {
        Notice(stringResource(R.string.storage_broken))
        FailureNotice(action.failure)
        MainButton(
            stringResource(R.string.start_again),
            { isAsking = true },
            isMain = false,
            isBusy = action.isRunning,
        )
    }
    if (isAsking) {
        Confirmation(
            stringResource(R.string.start_again_title),
            stringResource(R.string.start_again_text),
            stringResource(R.string.start_again),
            { isAsking = false },
            { action.run { session.startAgain() } },
        )
    }
}
