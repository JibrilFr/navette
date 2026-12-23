package io.github.jibrilfr.navette.ui

import android.annotation.SuppressLint
import android.app.ActivityManager
import android.app.NotificationManager
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.os.PowerManager
import android.provider.Settings
import androidx.core.net.toUri
import io.github.jibrilfr.navette.platform.Notifications

/** Whether Android lets the app run when it is not on the screen. */
enum class Background { FREE, LIMITED, FORBIDDEN }

fun background(context: Context): Background {
    val power = context.getSystemService(PowerManager::class.java)
    return when {
        context.getSystemService(ActivityManager::class.java).isBackgroundRestricted -> Background.FORBIDDEN
        power.isIgnoringBatteryOptimizations(context.packageName) -> Background.FREE
        else -> Background.LIMITED
    }
}

/** Asks Android to let the app run, or opens the settings where the person can allow it. */
@SuppressLint("BatteryLife")
fun allowBackground(context: Context) {
    val uri = "package:${context.packageName}".toUri()
    val details = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, uri)
    val request = Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, uri)
    try {
        context.startActivity(if (background(context) == Background.LIMITED) request else details)
    } catch (_: ActivityNotFoundException) {
        context.startActivity(details)
    }
}

/** Whether the permanent notification is shown: the person can turn off its channel alone. */
fun isConnectionShown(context: Context): Boolean {
    val manager = context.getSystemService(NotificationManager::class.java)
    val channel = manager.getNotificationChannel(Notifications.CONNECTION)
    return manager.areNotificationsEnabled() && channel?.importance != NotificationManager.IMPORTANCE_NONE
}

/** Opens the settings of the permanent notification alone. */
fun openConnectionSettings(context: Context) =
    context.startActivity(
        Intent(Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS)
            .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
            .putExtra(Settings.EXTRA_CHANNEL_ID, Notifications.CONNECTION),
    )
