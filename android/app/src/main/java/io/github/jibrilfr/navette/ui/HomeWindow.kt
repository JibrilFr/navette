package io.github.jibrilfr.navette.ui

import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue

/** The windows that the home screen opens by itself: each one only once, and never two at the same opening. */
enum class HomeWindow { NONE, NOTIFICATIONS, HIDING }

/**
 * Which window is open. The app asks to show notifications the first time. It offers to hide the permanent one at a
 * later opening, once the person has seen what it looks like.
 */
internal fun homeWindow(
    canAskNotifications: Boolean,
    wasAsked: Boolean,
    isConnectionShown: Boolean,
    wasSeenBefore: Boolean,
    wasOffered: Boolean,
) = when {
    canAskNotifications && !wasAsked -> HomeWindow.NOTIFICATIONS
    isConnectionShown && wasSeenBefore && !wasOffered -> HomeWindow.HIDING
    else -> HomeWindow.NONE
}

/** Coming back after a moment is a new opening. Turning the phone, or picking a file, is not. */
internal fun isNewOpening(
    leftAt: Long?,
    now: Long,
) = leftAt == null || now - leftAt >= ABSENCE

private const val ABSENCE = 10 * 60 * 1000L
