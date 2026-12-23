package io.github.jibrilfr.navette

import android.app.Application
import io.github.jibrilfr.navette.platform.Clipboard
import io.github.jibrilfr.navette.platform.Notifications
import io.github.jibrilfr.navette.platform.OutgoingFiles

/** Holds the only [Session] of the app, shared by its screens, its service, its tile and its share menu. */
class NavetteApp : Application() {
    val session: Session by lazy { Session(this) }

    override fun onCreate() {
        super.onCreate()
        Notifications.createChannels(this)
        Clipboard.forgetImages(this)
        OutgoingFiles.clearLeftovers(this)
        session.start()
    }
}
