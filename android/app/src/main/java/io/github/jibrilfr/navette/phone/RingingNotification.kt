package io.github.jibrilfr.navette.phone

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.media.AudioAttributes
import android.media.RingtoneManager
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.platform.Notifications
import io.github.jibrilfr.navette.platform.channel

/** The notification whose sound repeats until the person finds the phone. */
object RingingNotification {
    private const val CHANNEL = "ringing"
    private const val ID = 4

    /** Android stops it by itself, even if the app does not. */
    private const val TIMEOUT = 70_000L

    /** Its sound uses the volume of the alarms, which a silent phone still plays. */
    fun channel(context: Context): NotificationChannel {
        val sound = RingtoneManager.getDefaultUri(RingtoneManager.TYPE_RINGTONE)
        val asAlarm = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_ALARM).build()
        val channel = channel(context, CHANNEL, R.string.channel_ringing, NotificationManager.IMPORTANCE_HIGH)
        channel.setSound(sound, asAlarm)
        channel.enableVibration(true)
        return channel
    }

    /** Whether the phone would be heard: the person may have turned these notifications off. */
    fun isAllowed(context: Context): Boolean {
        val manager = NotificationManagerCompat.from(context)
        val importance = manager.getNotificationChannelCompat(CHANNEL)?.importance
        return manager.areNotificationsEnabled() && importance != NotificationManager.IMPORTANCE_NONE
    }

    fun show(context: Context) {
        val intent = Intent(context, StopRinging::class.java)
        val stop = PendingIntent.getBroadcast(context, 0, intent, PendingIntent.FLAG_IMMUTABLE)
        val notification =
            Notifications
                .builder(context, CHANNEL)
                .setContentTitle(context.getString(R.string.ringing))
                .setCategory(NotificationCompat.CATEGORY_ALARM)
                .setPriority(NotificationCompat.PRIORITY_MAX)
                .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
                .setDeleteIntent(stop)
                .addAction(R.drawable.ic_close, context.getString(R.string.stop_ringing), stop)
                .setTimeoutAfter(TIMEOUT)
        Notifications.show(context, ID, notification) { it.flags = it.flags or Notification.FLAG_INSISTENT }
    }

    fun hide(context: Context) = NotificationManagerCompat.from(context).cancel(ID)
}
