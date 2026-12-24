package io.github.jibrilfr.navette.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.core.Device

/** The last step of the first launch: [own] is this device, which already has a name. */
@Composable
fun NameScreen(
    session: Session,
    own: Device,
    onDone: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val action = rememberAction()
    var name by rememberSaveable { mutableStateOf(own.name) }
    Page(stringResource(R.string.name_title), null, modifier) {
        Explanation(R.string.name_text)
        NameField(name, { name = it })
        FailureNotice(action.failure)
        MainButton(
            stringResource(R.string.go_on),
            {
                action.run {
                    if (isRenamed(own, name)) session.ask { it.rename(own.id, name) }
                    onDone()
                }
            },
            isEnabled = name.isNotBlank(),
            isBusy = action.isRunning,
        )
    }
}

/** Whether what the person typed is another name: the other devices are only told if it is. */
internal fun isRenamed(
    device: Device,
    name: String,
) = name.trim() != device.name
