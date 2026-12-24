package io.github.jibrilfr.navette.ui

import android.content.Context
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.core.content.edit
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.newSetupCode

private const val DEPLOY_URL =
    "https://deploy.workers.cloudflare.com/?url=https://github.com/JibrilFr/navette/tree/main/server"

/** Deploys a relay with a copy of the code on GitHub, then creates the network. */
@Composable
fun GitHubScreen(
    session: Session,
    isCreating: Boolean,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val action = rememberAction()
    // Kept until the relay accepts it: the person may close the app while the relay is deployed.
    val kept = remember { context.getSharedPreferences("setup", Context.MODE_PRIVATE) }
    var code by rememberSaveable {
        mutableStateOf(kept.getString("code", null) ?: newSetupCode().also { kept.edit { putString("code", it) } })
    }
    var relay by rememberSaveable { mutableStateOf("") }
    var name by rememberSaveable { mutableStateOf(defaultName(context)) }
    Page(stringResource(R.string.create_title), onBack, modifier) {
        Explanation(R.string.create_text)
        Step(R.string.create_step_code)
        Field(
            code,
            {
                code = it
                kept.edit { putString("code", it) }
            },
            R.string.setup_code,
            keyboard = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Ascii),
        )
        CopyButton(code, isSecret = true)
        Step(R.string.create_step_deploy)
        MainButton(
            stringResource(R.string.open_cloudflare),
            { openPage(context, DEPLOY_URL) },
            isPage = true,
            isMain = false,
        )
        Step(R.string.create_step_address)
        Explanation(R.string.create_address_help)
        AddressField(relay, { relay = it })
        NameField(name, { name = it })
        FailureNotice(action.failure)
        MainButton(
            stringResource(R.string.create_button),
            {
                action.run {
                    val language = wordLanguage(context)
                    session.creator.create(relay, code, name, deviceKind(context), language)
                    kept.edit { clear() }
                }
            },
            isEnabled = relay.isNotBlank() && name.isNotBlank(),
            isBusy = action.isRunning || isCreating,
        )
    }
}
