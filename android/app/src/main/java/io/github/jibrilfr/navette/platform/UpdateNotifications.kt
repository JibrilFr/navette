package io.github.jibrilfr.navette.platform

import android.content.Context
import androidx.annotation.StringRes
import androidx.core.app.NotificationCompat
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.updates.UpdateNotices

/** Tells about the versions of Navette when nobody looks at the app. */
class UpdateNotifications(
    private val context: Context,
) : UpdateNotices {
    override fun found(version: String) = tell(R.string.update_available, version)

    override fun installed(version: String) = tell(R.string.update_installed, version)

    private fun tell(
        @StringRes text: Int,
        version: String,
    ) {
        val notification =
            Notifications
                .builder(context, Notifications.UPDATES)
                .setContentTitle(context.getString(text, version))
                .setContentIntent(Notifications.open(context))
                .setPriority(NotificationCompat.PRIORITY_LOW)
                .setAutoCancel(true)
        Notifications.show(context, UPDATE_ID, notification)
    }

    override fun hide() = Notifications.hide(context, UPDATE_ID)

    private companion object {
        const val UPDATE_ID = 13
    }
}
