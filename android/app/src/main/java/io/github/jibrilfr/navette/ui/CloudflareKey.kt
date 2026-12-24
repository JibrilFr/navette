package io.github.jibrilfr.navette.ui

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.Failure
import io.github.jibrilfr.navette.core.relayKeyPage

private const val KEYS_URL = "https://dash.cloudflare.com/profile/api-tokens"

/** The key that the person pasted. It is only there: turning the screen or leaving it forgets it. */
@OptIn(ExperimentalFoundationApi::class)
internal class PastedKey {
    val field = TextFieldState()
    val isBlank get() = field.text.isBlank()

    fun forget() {
        field.clearText()
        field.undoState.clearHistory()
    }

    /** Runs [action] with the key, which stays only if the same one can work later. */
    suspend fun use(action: suspend (key: String) -> Unit) {
        try {
            action(field.text.toString())
            forget()
        } catch (failure: Failure) {
            if (!failure.canPass()) forget()
            throw failure
        }
    }
}

/** Whether trying again with the same key makes sense. */
internal fun Failure.canPass() = this is Failure.Unreachable || this is Failure.Busy

@Composable
internal fun rememberPastedKey() = remember { PastedKey() }

/** How to create a key, and where to paste it. */
@Composable
internal fun KeySteps(
    key: PastedKey,
    isEnabled: Boolean,
) {
    val context = LocalContext.current
    Step(R.string.key_step_create)
    MainButton(
        stringResource(R.string.key_create),
        { openPage(context, relayKeyPage()) },
        isMain = false,
        isPage = true,
        isEnabled = isEnabled,
    )
    Explanation(R.string.key_create_help)
    Step(R.string.key_step_paste)
    SecretField(key.field, R.string.key_field, isEnabled = isEnabled)
    Explanation(R.string.key_warning)
}

/** Once the key was used. */
@Composable
internal fun DeleteKeyNotice(modifier: Modifier = Modifier) {
    val context = LocalContext.current
    ActionNotice(
        stringResource(R.string.key_delete),
        stringResource(R.string.key_delete_open),
        { openPage(context, KEYS_URL) },
        modifier,
        isPage = true,
    )
}
