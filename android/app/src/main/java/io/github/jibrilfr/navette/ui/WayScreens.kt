package io.github.jibrilfr.navette.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.platform.Right

/** The two ways the devices can meet. */
@Composable
fun WayScreen(
    onInternet: () -> Unit,
    onLocal: () -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Page(stringResource(R.string.way_title), onBack, modifier) {
        Frame {
            LinkRow(
                stringResource(R.string.way_internet),
                R.drawable.ic_stat_navette,
                onInternet,
                detail = stringResource(R.string.way_internet_detail),
            )
            LinkRow(
                stringResource(R.string.way_local),
                R.drawable.ic_phone,
                onLocal,
                detail = stringResource(R.string.way_local_detail),
            )
        }
    }
}

/** Creates a network without a relay. */
@Composable
fun CreateLocalScreen(
    session: Session,
    rights: Rights,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val action = rememberAction()
    var name by rememberSaveable { mutableStateOf(defaultName(context)) }
    Page(stringResource(R.string.way_local), onBack, modifier) {
        Explanation(R.string.local_text)
        NameField(name, { name = it })
        FailureNotice(action.failure)
        MainButton(
            stringResource(R.string.local_button),
            {
                action.run {
                    rights.ask(Right.NEARBY)
                    session.ask { it.createLocal(name, deviceKind(context)) }
                }
            },
            isEnabled = name.isNotBlank(),
            isBusy = action.isRunning,
        )
        NearbyNotice(rights)
    }
}
