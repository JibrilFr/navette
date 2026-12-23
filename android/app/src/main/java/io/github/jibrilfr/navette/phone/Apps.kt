package io.github.jibrilfr.navette.phone

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.edit

/** An app that can send notifications. */
data class PhoneApp(
    val id: String,
    val name: String,
)

/** How often each app notifies, to show the most talkative ones first. Only numbers are kept. */
object Frequencies {
    private const val STORE = "notification_counts"

    fun count(
        context: Context,
        app: String,
    ) {
        val counts = context.getSharedPreferences(STORE, Context.MODE_PRIVATE)
        counts.edit { putInt(app, counts.getInt(app, 0) + 1) }
    }

    fun of(context: Context): Map<String, Int> =
        context.getSharedPreferences(STORE, Context.MODE_PRIVATE).all.mapValues { it.value as? Int ?: 0 }
}

/** The apps that the person can open, the most talkative first. */
fun phoneApps(context: Context): List<PhoneApp> {
    val packages = context.packageManager
    val launcher = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
    val frequencies = Frequencies.of(context)
    return packages
        .queryIntentActivities(launcher, 0)
        .map { it.activityInfo.packageName }
        .distinct()
        .filter { it != context.packageName }
        .map { PhoneApp(it, appName(context, it)) }
        .sortedWith(compareBy({ -(frequencies[it.id] ?: 0) }, { it.name.lowercase() }))
}

fun appName(
    context: Context,
    app: String,
): String =
    try {
        val packages = context.packageManager
        packages.getApplicationLabel(packages.getApplicationInfo(app, 0)).toString()
    } catch (_: PackageManager.NameNotFoundException) {
        app
    }

/** Whether the person let Navette read the notifications, in the settings of Android. */
fun canReadNotifications(context: Context) =
    context.packageName in NotificationManagerCompat.getEnabledListenerPackages(context)

fun notificationListener(context: Context) = ComponentName(context, PhoneNotifications::class.java)
