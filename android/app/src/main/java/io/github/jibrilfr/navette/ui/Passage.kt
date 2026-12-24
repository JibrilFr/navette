package io.github.jibrilfr.navette.ui

import androidx.compose.animation.AnimatedVisibilityScope
import androidx.compose.animation.SharedTransitionScope
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier

/**
 * Lets a part of a screen go to its place in the next one. What has the same key in both screens is the same thing.
 */
class Passage(
    internal val screens: SharedTransitionScope,
    internal val screen: AnimatedVisibilityScope,
)

/** For something that looks the same in both screens. A text must not move: it would cross the others. */
@Composable
internal fun Modifier.same(
    passage: Passage,
    key: String,
): Modifier = with(passage.screens) { this@same.sharedElement(rememberSharedContentState(key), passage.screen) }
