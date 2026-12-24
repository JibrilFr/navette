package io.github.jibrilfr.navette.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.Pairing

/** What both devices show once the code was read. [end] is what the button says once it worked. */
@Composable
internal fun PairingSteps(
    session: Session,
    pairing: Pairing,
    other: Device?,
    onRetry: () -> Unit,
    onDone: () -> Unit,
    @StringRes end: Int = R.string.finish,
) {
    val answer = rememberAction()
    // They stay in sight until the other device answers too: the person may still be comparing.
    var icons by remember { mutableStateOf(ByteArray(0)) }
    if (pairing is Pairing.Comparing) SideEffect { icons = pairing.icons }
    when (pairing) {
        Pairing.None, Pairing.Opening, is Pairing.Showing, is Pairing.ShowingCode -> {
            Waiting(R.string.connecting)
        }

        is Pairing.Comparing -> {
            Explanation(R.string.compare_text)
            CheckIcons(pairing.icons)
            MainButton(stringResource(R.string.icons_same), { answer.run { session.ask { it.answerIcons(true) } } })
            MainButton(
                stringResource(R.string.icons_different),
                { answer.run { session.ask { it.answerIcons(false) } } },
                isMain = false,
            )
        }

        Pairing.Finishing -> {
            if (icons.isNotEmpty()) CheckIcons(icons)
            Waiting(R.string.confirm_on_other)
        }

        Pairing.Done -> {
            LinkedDevices(other)
            Explanation(R.string.pairing_done)
            BackgroundNotice()
            MainButton(stringResource(end), onDone)
        }

        is Pairing.Failed -> {
            FailureNotice(pairing.v1)
            MainButton(stringResource(R.string.retry), onRetry)
        }
    }
}

@Composable
private fun Waiting(
    @StringRes text: Int,
) {
    Column(Modifier.fillMaxWidth().padding(32.dp), Arrangement.spacedBy(20.dp), Alignment.CenterHorizontally) {
        CircularProgressIndicator(color = LocalPalette.current.accent)
        Explanation(text)
    }
}
