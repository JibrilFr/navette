package io.github.jibrilfr.navette.ui

import android.widget.Toast
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.platform.LocalContext
import io.github.jibrilfr.navette.Creation
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.core.Pairing

/** What becomes of a code that another app scanned. */
internal enum class Scanned {
    /** The link may have started the app: it is not known yet whether this device has a network. */
    WAITING,

    /** It is only useful to a device without a network. */
    ALREADY_LINKED,

    /** A link must not interrupt what the person does: it can be scanned again. */
    IGNORED,
    JOINING,
}

/** What to do with a code, when the person asked for the screen [asked]. */
internal fun scanned(
    asked: String,
    view: View,
): Scanned =
    when {
        view.shown.state == null -> Scanned.WAITING
        view.network != null -> Scanned.ALREADY_LINKED
        view.pairing != Pairing.None || view.creation != Creation.None -> Scanned.IGNORED
        asked != Screens.HOME && asked !in JOIN_SCREENS -> Scanned.IGNORED
        else -> Scanned.JOINING
    }

/** Opens the screen to join when another app scanned a code. */
@Composable
internal fun OnScanned(
    session: Session,
    view: View,
    asked: String,
    onJoin: () -> Unit,
) {
    val join by rememberUpdatedState(onJoin)
    val context = LocalContext.current
    // Once for each code: what the person does with it next must not take it away.
    LaunchedEffect(view.scanned, view.shown.state == null) {
        if (view.scanned == null) return@LaunchedEffect
        when (scanned(asked, view)) {
            Scanned.WAITING -> {}

            Scanned.JOINING -> {
                join()
            }

            Scanned.IGNORED -> {
                session.scanned.value = null
            }

            Scanned.ALREADY_LINKED -> {
                session.scanned.value = null
                Toast.makeText(context, R.string.already_linked, Toast.LENGTH_LONG).show()
            }
        }
    }
}
