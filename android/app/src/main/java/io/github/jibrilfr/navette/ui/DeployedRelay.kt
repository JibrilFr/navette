package io.github.jibrilfr.navette.ui

import android.content.Context
import android.content.SharedPreferences
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.core.content.edit
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.newSetupCode

private const val DEPLOY_URL =
    "https://deploy.workers.cloudflare.com/?url=https://github.com/JibrilFr/navette/tree/main/server"

/** What the person needs to deploy a relay. */
@Stable
internal class Deployment(
    private val kept: SharedPreferences,
    code: MutableState<String>,
    relay: MutableState<String>,
) {
    /** Kept until the relay accepts it: the person may close the app while the relay is deployed. */
    var code by code
        private set
    var relay by relay

    fun change(code: String) {
        this.code = code
        kept.edit { putString(CODE, code) }
    }

    fun forget() = kept.edit { clear() }

    internal companion object {
        const val CODE = "code"
    }
}

@Composable
internal fun rememberDeployment(): Deployment {
    val context = LocalContext.current
    val kept = remember { context.getSharedPreferences("setup", Context.MODE_PRIVATE) }
    val code =
        rememberSaveable {
            val last = kept.getString(Deployment.CODE, null)
            mutableStateOf(last ?: newSetupCode().also { kept.edit { putString(Deployment.CODE, it) } })
        }
    val relay = rememberSaveable { mutableStateOf("") }
    return remember { Deployment(kept, code, relay) }
}

/** Cloudflare deploys the relay with a copy of the code on GitHub. */
@Composable
internal fun RelayWithGitHub(
    session: Session,
    deployment: Deployment,
    isRunning: Boolean,
) {
    val context = LocalContext.current
    val action = rememberAction()
    Accounts(isWithGitHub = true)
    Step(R.string.create_step_code)
    Field(
        deployment.code,
        deployment::change,
        R.string.setup_code,
        keyboard = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Ascii),
    )
    CopyButton(deployment.code, isSecret = true)
    Step(R.string.create_step_deploy)
    MainButton(
        stringResource(R.string.open_cloudflare),
        { openPage(context, DEPLOY_URL) },
        isMain = false,
        isPage = true,
    )
    Step(R.string.create_step_address)
    Explanation(R.string.create_address_help)
    AddressField(deployment.relay, { deployment.relay = it })
    FailureNotice(action.failure)
    MainButton(
        stringResource(R.string.create_button),
        {
            action.run {
                val (relay, code) = deployment.relay to deployment.code
                session.creator.create(relay, code, defaultName(context), deviceKind(context), wordLanguage(context))
                deployment.forget()
            }
        },
        isEnabled = deployment.relay.isNotBlank(),
        isBusy = action.isRunning || isRunning,
    )
}
