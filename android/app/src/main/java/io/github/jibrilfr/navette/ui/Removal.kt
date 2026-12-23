package io.github.jibrilfr.navette.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.Problem

/** This device is not in the network anymore, or its relay says so: it can join again, or leave. */
@Composable
fun RemovalNotice(
    problem: Problem,
    onJoinAgain: () -> Unit,
    onLeave: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var isJoining by rememberSaveable { mutableStateOf(false) }
    var isLeaving by rememberSaveable { mutableStateOf(false) }
    ActionNotice(
        stringResource(problem.message()),
        stringResource(R.string.join_again),
        { isJoining = true },
        modifier,
        isProblem = true,
        other = stringResource(R.string.leave_short),
        onOther = { isLeaving = true },
    )
    if (isJoining) {
        Confirmation(
            stringResource(R.string.join_again_title),
            stringResource(R.string.join_again_text),
            stringResource(R.string.join_again),
            { isJoining = false },
            onJoinAgain,
            isDangerous = false,
        )
    }
    if (isLeaving) {
        Confirmation(
            stringResource(R.string.leave_title),
            stringResource(R.string.leave_removed_text),
            stringResource(R.string.leave_short),
            { isLeaving = false },
            onLeave,
        )
    }
}

val Problem.isRemoval: Boolean get() = this == Problem.REMOVED || this == Problem.REFUSED
