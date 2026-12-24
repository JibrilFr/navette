package io.github.jibrilfr.navette.platform

import android.app.ActivityManager
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.provider.Settings
import androidx.core.content.edit
import androidx.core.net.toUri

/** Whether the links that the person shares with this device open by themselves. */
class LinkChoice(
    private val context: Context,
) {
    private val kept = context.getSharedPreferences("links", Context.MODE_PRIVATE)

    var isOn: Boolean
        get() = kept.getBoolean(ON, true)
        set(value) = kept.edit { putBoolean(ON, value) }

    /** The permission was already proposed with a link: once is enough. */
    var wasOffered: Boolean
        get() = kept.getBoolean(OFFERED, false)
        set(value) = kept.edit { putBoolean(OFFERED, value) }

    /** Since Android 10, an app that nobody sees can only open a screen with this permission. */
    val isAllowed get() = Settings.canDrawOverlays(context)

    /** Android does not give it on the phones with little memory. */
    val canAsk get() = !context.getSystemService(ActivityManager::class.java).isLowRamDevice

    fun settings() = Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, "package:${context.packageName}".toUri())

    fun openSettings() {
        try {
            context.startActivity(settings())
        } catch (_: ActivityNotFoundException) {
            context.startActivity(Intent(Settings.ACTION_SETTINGS))
        }
    }

    private companion object {
        const val ON = "open"
        const val OFFERED = "offered"
    }
}

/** What becomes of a link that arrives. */
internal enum class LinkAnswer { OPEN, SHOW, SHOW_AND_OFFER }

/**
 * [isShared] when the person shared the link itself, and not a text or their clipboard. Android ignores the screens of
 * an app that is neither visible nor allowed, and says nothing: it must not be tried.
 */
internal fun linkAnswer(
    isShared: Boolean,
    isOn: Boolean,
    isInUse: Boolean,
    canOpen: Boolean,
    canOffer: Boolean,
) = when {
    !isShared || !isOn -> LinkAnswer.SHOW
    canOpen -> if (isInUse) LinkAnswer.OPEN else LinkAnswer.SHOW
    canOffer -> LinkAnswer.SHOW_AND_OFFER
    else -> LinkAnswer.SHOW
}
