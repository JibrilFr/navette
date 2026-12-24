package io.github.jibrilfr.navette.platform

import android.app.ForegroundServiceStartNotAllowedException
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import io.github.jibrilfr.navette.NavetteApp
import io.github.jibrilfr.navette.core.Network

/** Keeps the app running, so that it receives what is copied on the other devices at once. */
class SyncService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(
        intent: Intent?,
        flags: Int,
        startId: Int,
    ): Int {
        val shown = (application as NavetteApp).session.shown.value
        val type =
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE
            } else {
                0
            }
        val notification = Notifications.connection(application, shown.state?.network)
        try {
            ServiceCompat.startForeground(this, Notifications.CONNECTION_ID, notification, type)
        } catch (problem: IllegalStateException) {
            // Android started the service again, but does not allow it now.
            Log.w("Navette", "not in the foreground: ${problem::class.simpleName}")
            stopSelf()
            return START_NOT_STICKY
        }
        isRunning = true
        if (shown.state != null && shown.state.network == null) stopSelf()
        return START_STICKY
    }

    override fun onDestroy() {
        isRunning = false
        super.onDestroy()
    }

    companion object {
        @Volatile private var isRunning = false

        /** Starts, updates or stops the service. */
        fun update(
            context: Context,
            network: Network?,
        ) {
            val intent = Intent(context, SyncService::class.java)
            when {
                network == null -> context.stopService(intent)
                isRunning -> notify(context, network)
                else -> start(context, intent)
            }
        }

        private fun notify(
            context: Context,
            network: Network,
        ) {
            // The notification of a service is shown in the task manager even without the permission.
            try {
                val notification = Notifications.connection(context, network)
                NotificationManagerCompat.from(context).notify(Notifications.CONNECTION_ID, notification)
            } catch (problem: SecurityException) {
                Log.w("Navette", "notification not shown: ${problem::class.simpleName}")
            }
        }

        private fun start(
            context: Context,
            intent: Intent,
        ) {
            try {
                ContextCompat.startForegroundService(context, intent)
            } catch (problem: IllegalStateException) {
                // The app was started in the background, for something short. It starts the next time it is opened.
                val isExpected =
                    Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
                        problem is ForegroundServiceStartNotAllowedException
                if (!isExpected) throw problem
            }
        }
    }
}
