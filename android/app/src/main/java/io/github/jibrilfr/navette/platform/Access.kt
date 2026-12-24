package io.github.jibrilfr.navette.platform

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.provider.Settings
import androidx.core.app.ActivityCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import androidx.core.content.edit
import androidx.core.net.toUri
import io.github.jibrilfr.navette.phone.Calls

/** Something that Android asks the person about. [permission] is null if this version of Android does not ask. */
enum class Right(
    val permission: String?,
) {
    NOTIFICATIONS(
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) Manifest.permission.POST_NOTIFICATIONS else null,
    ),
    NEARBY(LocalNetwork.permission),
    CAMERA(Manifest.permission.CAMERA),
    CALLS(Calls.PERMISSION),
    ;

    fun isGranted(context: Context): Boolean =
        when {
            // The person can also turn them off in the settings.
            this == NOTIFICATIONS -> NotificationManagerCompat.from(context).areNotificationsEnabled()

            permission == null -> true

            else -> ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED
        }

    /** Where the person can give it when Android does not ask anymore. */
    fun openSettings(context: Context) {
        val intent =
            if (this == NOTIFICATIONS) {
                Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                    .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
            } else {
                Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, "package:${context.packageName}".toUri())
            }
        context.startActivity(intent)
    }
}

enum class Access {
    GRANTED,

    /** Android can still show its question. */
    CAN_ASK,

    /** Android does not ask anymore: only its settings can change it. */
    BLOCKED,
}

/**
 * Android does not say that it will not ask anymore. It only wants an explanation ([wantsReason]) after a first
 * refusal, and not after the last one.
 */
internal fun access(
    isGranted: Boolean,
    wasRefused: Boolean,
    wantsReason: Boolean,
) = when {
    isGranted -> Access.GRANTED
    wasRefused && !wantsReason -> Access.BLOCKED
    else -> Access.CAN_ASK
}

/**
 * Whether the person refused a right, after what they answered this time. One that was given starts again from nothing:
 * Android takes it back after "Only this time", and can then ask again.
 */
internal fun isRefused(
    wasRefused: Boolean,
    isGranted: Boolean,
    isInstant: Boolean,
    wantsReason: Boolean,
) = !isGranted && (wasRefused || isInstant || wantsReason)

/** What the person answered to Android, which only tells a part of it. */
class Answers(
    private val activity: Activity,
) {
    private val kept = activity.getSharedPreferences("permissions", Context.MODE_PRIVATE)

    fun access(right: Right): Access {
        // Without a permission, only the settings can change it.
        val wasRefused = right.permission == null || kept.getBoolean(right.name, false)
        return access(right.isGranted(activity), wasRefused, wantsReason(right))
    }

    /** [isInstant] when Android answered by itself, without a question. */
    fun answered(
        right: Right,
        isInstant: Boolean,
    ) {
        val wasRefused = kept.getBoolean(right.name, false)
        val isRefused = isRefused(wasRefused, right.isGranted(activity), isInstant, wantsReason(right))
        if (isRefused != wasRefused) kept.edit { putBoolean(right.name, isRefused) }
    }

    /** The settings of Android may have changed meanwhile. */
    fun check() = Right.entries.forEach { answered(it, isInstant = false) }

    private fun wantsReason(right: Right) =
        right.permission != null && ActivityCompat.shouldShowRequestPermissionRationale(activity, right.permission)

    companion object {
        /** In milliseconds. Nobody reads and answers a question so fast, and Android answers before by itself. */
        const val INSTANT = 500L
    }
}
