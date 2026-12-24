package io.github.jibrilfr.navette.ui

import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.retain.retain
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.closePairing
import io.github.jibrilfr.navette.platform.Access
import io.github.jibrilfr.navette.platform.Right
import kotlinx.coroutines.launch

/** Joins the network of the device that shows a code. */
@Composable
internal fun JoinScreen(
    place: Place,
    kit: Kit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val session = kit.session
    val hasCamera = hasCamera(LocalContext.current)
    val joiner = rememberJoiner(session, kit.rights)
    // It survives a turn of the screen, but is never written anywhere.
    val typed = retain { TypedCode() }
    val shown = joining(place.view, place.screen == Screens.JOIN_CODE, hasCamera)
    val title = if (shown == Joining.TYPING) R.string.type_title else R.string.welcome_join
    Page(stringResource(title), onBack, modifier) {
        when (shown) {
            Joining.STEPS -> {
                val other =
                    place.view.network
                        ?.devices
                        ?.singleOrNull { !it.isThis }
                PairingSteps(
                    session,
                    place.view.pairing,
                    other,
                    session::closePairing,
                    { kit.navigation.goOn(place.screen) },
                    R.string.go_on,
                )
            }

            Joining.CONFIRMING -> {
                Explanation(R.string.scanned_text)
                FailureNotice(joiner.failure)
                MainButton(
                    stringResource(R.string.join_button),
                    { place.view.scanned?.let { joiner.join(it) } },
                    isBusy = joiner.isRunning,
                )
                NearbyNotice(kit.rights)
            }

            Joining.SCANNING -> {
                Explanation(R.string.scan_text)
                CameraSquare(kit.rights, { joiner.join(it) })
                FailureNotice(joiner.failure)
                MainButton(
                    stringResource(R.string.type_code),
                    { kit.navigation.open(Screens.JOIN_CODE) },
                    isMain = false,
                )
                NearbyNotice(kit.rights)
            }

            Joining.TYPING -> {
                TypedCodeFields(typed)
                FailureNotice(joiner.failure)
                MainButton(
                    stringResource(R.string.join_button),
                    { joiner.join(typed.code, typed.relay) },
                    isEnabled = typed.code.isNotBlank(),
                    isBusy = joiner.isRunning,
                )
                NearbyNotice(kit.rights)
            }
        }
    }
}

/** What the person typed. */
@Stable
private class TypedCode {
    var code by mutableStateOf("")
    var relay by mutableStateOf("")
}

@Composable
private fun TypedCodeFields(typed: TypedCode) {
    Explanation(R.string.type_text)
    Field(
        typed.code,
        { typed.code = it },
        R.string.code_field,
        keyboard = KeyboardOptions(KeyboardCapitalization.Characters, autoCorrectEnabled = false, KeyboardType.Ascii),
    )
    Field(
        typed.relay,
        { typed.relay = it },
        R.string.relay_address,
        keyboard = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Uri),
        help = R.string.relay_if_far,
        example = R.string.relay_example,
    )
}

/** Finding a device on the same network needs a permission: says so before Android asks, or once it was refused. */
@Composable
internal fun NearbyNotice(rights: Rights) {
    val scope = rememberCoroutineScope()
    when (rights.access(Right.NEARBY)) {
        Access.GRANTED -> {}

        Access.CAN_ASK -> {
            Explanation(R.string.nearby_explained)
        }

        Access.BLOCKED -> {
            RightNotice(R.string.nearby_needed, { scope.launch { rights.allow(Right.NEARBY) } })
        }
    }
}
