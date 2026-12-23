package io.github.jibrilfr.navette

import android.app.Application
import io.github.jibrilfr.navette.platform.Notifications
import io.github.jibrilfr.navette.platform.OutgoingFiles
import io.github.jibrilfr.navette.platform.PastedImages

/** Holds the only [Session] of the app, shared by its screens, its service, its tile and its share menu. */
class NavetteApp : Application() {
    val session: Session by lazy { Session(this) }

    override fun onCreate() {
        super.onCreate()
        Notifications.createChannels(this)
        PastedImages.forget(this)
        OutgoingFiles.clearLeftovers(this)
        session.start()
    }
}
