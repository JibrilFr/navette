package io.github.jibrilfr.navette.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.heightIn
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.keepScreenOn
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.jibrilfr.navette.Creation
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.RelayCare
import io.github.jibrilfr.navette.RelayNews
import io.github.jibrilfr.navette.Session

/** Creates a network with a relay, that the person puts on Cloudflare in one of two ways. */
@Composable
fun CreateScreen(
    session: Session,
    running: Creation.Running?,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    // What was typed in one way stays there while the person looks at the other one.
    val key = rememberPastedKey()
    val deployment = rememberDeployment()
    var isWithGitHub by rememberSaveable { mutableStateOf(running?.isWithKey == false) }
    Page(stringResource(R.string.create_title), onBack, modifier) {
        RelayWays(isWithGitHub, { isWithGitHub = it }, isEnabled = running == null)
        if (isWithGitHub) {
            RelayWithGitHub(session, deployment, running != null)
        } else {
            RelayWithKey(session, key, running != null)
        }
    }
}

/** Navette puts the relay on the Cloudflare account of the person. */
@Composable
private fun RelayWithKey(
    session: Session,
    key: PastedKey,
    isRunning: Boolean,
) {
    val context = LocalContext.current
    val action = rememberAction()
    val installed by session.creator.installed.collectAsStateWithLifecycle()
    val isBusy = action.isRunning || isRunning
    val isInstalling = isBusy && installed == null
    if (installed == null) {
        Accounts(isWithGitHub = false)
        KeySteps(key, !isBusy)
    } else {
        Explanation(R.string.installed_text)
    }
    action.failure?.let { Notice(stringResource(it.cloudflareMessage())) }
    MainButton(
        stringResource(installLabel(isInstalling, installed != null)),
        {
            action.run {
                key.use {
                    session.creator.install(it, defaultName(context), deviceKind(context), wordLanguage(context))
                }
            }
        },
        isEnabled = isBusy || installed != null || !key.isBlank,
        isBusy = isBusy,
    )
    if (isInstalling) Explanation(R.string.installing_help, Modifier.keepScreenOn())
    if (!isBusy && installed != null) TextLink(R.string.install_again, session.creator::forgetInstalled)
}

private fun installLabel(
    isInstalling: Boolean,
    isInstalled: Boolean,
) = when {
    isInstalling -> R.string.installing
    isInstalled -> R.string.create_button
    else -> R.string.install_button
}

/** Replaces the relay by the one that this app contains. */
@Composable
fun UpdateRelayScreen(
    care: RelayCare,
    relay: String,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val action = rememberAction()
    val key = rememberPastedKey()
    val news by care.news.collectAsStateWithLifecycle()
    val isBusy = action.isRunning || news.step == RelayNews.Step.UPDATING
    Page(stringResource(R.string.relay_update_title), onBack, modifier) {
        if (news.step == RelayNews.Step.UPDATED) {
            Notice(stringResource(R.string.relay_updated), isProblem = false)
            DeleteKeyNotice()
            MainButton(stringResource(R.string.finish), onBack)
            return@Page
        }
        Explanation(R.string.relay_update_text)
        KeySteps(key, !isBusy)
        action.failure?.let { Notice(stringResource(it.cloudflareMessage())) }
        MainButton(
            stringResource(if (isBusy) R.string.relay_updating else R.string.update),
            { action.run { key.use { care.update(it, relay) } } },
            isEnabled = isBusy || !key.isBlank,
            isBusy = isBusy,
        )
        if (isBusy) {
            Explanation(R.string.installing_help, Modifier.keepScreenOn())
        } else {
            Step(R.string.relay_github_title)
            Explanation(R.string.relay_github_text)
        }
    }
}

/** Another way, that few people need. */
@Composable
internal fun TextLink(
    @StringRes text: Int,
    onClick: () -> Unit,
) {
    TextButton(onClick, Modifier.heightIn(min = 48.dp), contentPadding = PaddingValues(0.dp)) {
        Text(
            stringResource(text),
            color = LocalPalette.current.soft,
            textDecoration = TextDecoration.Underline,
            style = MaterialTheme.typography.bodyMedium,
        )
    }
}
