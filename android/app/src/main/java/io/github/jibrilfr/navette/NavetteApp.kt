package io.github.jibrilfr.navette

import android.app.Application
import android.app.LocaleManager
import android.content.res.Configuration
import android.content.res.Resources
import android.os.Build
import io.github.jibrilfr.navette.platform.Notifications
import io.github.jibrilfr.navette.platform.OutgoingFiles
import io.github.jibrilfr.navette.platform.PastedImages
import io.github.jibrilfr.navette.platform.Photos

/** Holds the only [Session] of the app, shared by its screens, its service, its tile and its share menu. */
class NavetteApp : Application() {
    val session: Session by lazy { Session(this) }

    /** In the language that the person chose for this app in the settings of Android. */
    private var translated: Resources? = null

    override fun getResources(): Resources = translated ?: super.getResources()

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        translate()
    }

    /**
     * Android forgets this language once the last screen of the app is closed: the notifications that come next would
     * be in the language of the phone.
     */
    private fun translate() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
        val chosen = getSystemService(LocaleManager::class.java).applicationLocales
        val language = Configuration().apply { setLocales(chosen) }
        translated = if (chosen.isEmpty) null else createConfigurationContext(language).resources
    }

    override fun onCreate() {
        super.onCreate()
        translate()
        Notifications.createChannels(this)
        PastedImages.forgetOld(this)
        Photos.forgetOld(this)
        OutgoingFiles.clearLeftovers(this)
        session.start()
    }
}
