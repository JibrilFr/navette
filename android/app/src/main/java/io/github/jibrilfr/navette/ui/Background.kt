package io.github.jibrilfr.navette.ui

import android.annotation.SuppressLint
import android.app.ActivityManager
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.os.PowerManager
import android.provider.Settings
import androidx.core.net.toUri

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
