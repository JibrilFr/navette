package io.github.jibrilfr.navette.ui

import android.app.Activity
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.LifecycleResumeEffect
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.platform.Access
import io.github.jibrilfr.navette.platform.Answers
import io.github.jibrilfr.navette.platform.Right

/** Asks the person for what Android protects. It never asks by itself: only after a tap that explains why. */
@Stable
class Rights(
    private val activity: Activity,
    private val onGranted: (Right) -> Unit,
) {
    private val answers = Answers(activity)
    private var checks by mutableIntStateOf(0)
    private var known = granted()
    private val question = Question()
    internal var launch: (String) -> Unit = {}

    fun access(right: Right): Access {
        // Read, so that the screens are drawn again when an answer may have changed.
        checks
        return answers.access(right)
    }

    fun isGranted(right: Right) = access(right) == Access.GRANTED

    /** Asks if Android can still ask. Returns whether it is allowed in the end. */
    suspend fun ask(right: Right): Boolean {
        if (access(right) == Access.CAN_ASK) askAndroid(right)
        return isGranted(right)
    }

    /**
     * The person wants to allow it. Android does not say when it can ask again, so it always has to try. Its settings
     * are only opened if it shows nothing.
     */
    suspend fun allow(right: Right) {
        // A second tap, while the question appears.
        if (question.isOpen || isGranted(right)) return
        if (askAndroid(right) != Answerer.PERSON && !isGranted(right)) right.openSettings(activity)
    }

    private suspend fun askAndroid(right: Right): Answerer? =
        right.permission?.let { question.ask(right) { launch(it) } }

    internal fun answered() =
        question.answered { right, isInstant ->
            answers.answered(right, isInstant)
            check()
        }

    /** The settings of Android may have changed meanwhile. */
    internal fun check() {
        checks++
        answers.check()
        val now = granted()
        (now - known).forEach(onGranted)
        known = now
    }

    private fun granted() = Right.entries.filter { it.isGranted(activity) }.toSet()
}

@Composable
fun rememberRights(onGrant: (Right) -> Unit): Rights? {
    val activity = LocalActivity.current ?: return null
    val current by rememberUpdatedState(onGrant)
    val rights = remember(activity) { Rights(activity) { current(it) } }
    val launcher =
        rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { rights.answered() }
    rights.launch = launcher::launch
    LifecycleResumeEffect(rights) {
        rights.check()
        onPauseOrDispose {}
    }
    return rights
}

/** Says what does not work without a permission, with a way to give it. */
@Composable
fun RightNotice(
    @StringRes text: Int,
    onAllow: () -> Unit,
    modifier: Modifier = Modifier,
    onLater: (() -> Unit)? = null,
) = ActionNotice(
    stringResource(text),
    stringResource(R.string.allow),
    onAllow,
    modifier,
    other = onLater?.let { stringResource(R.string.not_now) },
    onOther = onLater ?: {},
)
