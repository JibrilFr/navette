package io.github.jibrilfr.navette.platform

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import io.github.jibrilfr.navette.NavetteApp

/** Starts the app with the phone, and after an update: [NavetteApp] does the rest. */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(
        context: Context,
        intent: Intent,
    ) {
        // The receiver is not exported, and nothing here depends on the intent: there is nothing to check but its name.
        if (intent.action != Intent.ACTION_BOOT_COMPLETED && intent.action != Intent.ACTION_MY_PACKAGE_REPLACED) return
        val session = (context.applicationContext as NavetteApp).session
        session.checkConnection()
        if (intent.action == Intent.ACTION_MY_PACKAGE_REPLACED) session.updates.installation.replaced()
    }
}
