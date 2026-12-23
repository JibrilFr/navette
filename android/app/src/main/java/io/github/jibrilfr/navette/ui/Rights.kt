package io.github.jibrilfr.navette.ui

import android.app.Activity
import android.os.SystemClock
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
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
import kotlinx.coroutines.CompletableDeferred

/** Asks the person for what Android protects. It never asks by itself: only after a tap that explains why. */
@Stable
class Rights(
    private val activity: Activity,
    private val onGranted: (Right) -> Unit,
) {
    private val answers = Answers(activity)
    private var checks by mutableIntStateOf(0)
    private var known = granted()
    private var asked: Asked? = null

    /** Android answered the last question by itself. */
    private var wasInstant = false
    internal var launch: (String) -> Unit = {}

    fun access(right: Right): Access {
        // Read, so that the screens are drawn again when an answer may have changed.
        checks
        return answers.access(right)
    }

    fun isGranted(right: Right) = access(right) == Access.GRANTED

    /** Asks if Android can still ask. Returns whether it is allowed in the end. */
    suspend fun ask(right: Right): Boolean {
        val permission = right.permission
        if (permission == null || access(right) != Access.CAN_ASK) return isGranted(right)
        val current = Asked(right, SystemClock.elapsedRealtime())
        asked = current
        launch(permission)
        return current.answer.await()
    }

    /** The person wants to allow it: Android asks, or its settings are opened. */
    suspend fun allow(right: Right) {
        val couldAsk = access(right) == Access.CAN_ASK
        wasInstant = false
        if (ask(right)) return
        val sawQuestion = couldAsk && !wasInstant
        if (!sawQuestion) right.openSettings(activity)
    }

    internal fun answered() {
        val current = asked ?: return
        asked = null
        wasInstant = SystemClock.elapsedRealtime() - current.time < INSTANT
        answers.answered(current.right, wasInstant)
        check()
        current.answer.complete(isGranted(current.right))
    }

    /** The settings of Android may have changed meanwhile. */
    internal fun check() {
        checks++
        val now = granted()
        (now - known).forEach(onGranted)
        known = now
    }

    private fun granted() = Right.entries.filter { it.isGranted(activity) }.toSet()

    private class Asked(
        val right: Right,
        val time: Long,
    ) {
        val answer = CompletableDeferred<Boolean>()
    }

    private companion object {
        /** Nobody reads and answers a question so fast. */
        const val INSTANT = 300L
    }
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
    right: Right,
    onAllow: () -> Unit,
    modifier: Modifier = Modifier,
    isNeeded: Boolean = false,
    onLater: (() -> Unit)? = null,
) {
    val text =
        when (right) {
            Right.NOTIFICATIONS -> R.string.notifications_refused
            Right.NEARBY -> if (isNeeded) R.string.nearby_needed else R.string.nearby_useful
            Right.CAMERA -> R.string.camera_refused
        }
    ActionNotice(
        stringResource(text),
        stringResource(R.string.allow),
        onAllow,
        modifier,
        other = onLater?.let { stringResource(R.string.not_now) },
        onOther = onLater ?: {},
    )
}
