package io.github.jibrilfr.navette.ui

/** The screens. The home screen, or the welcome screen, is always under the others. */
internal object Screens {
    const val HOME = "home"
    const val WAY = "way"
    const val CREATE = "create"
    const val CREATE_LOCAL = "create-local"
    const val JOIN = "join"
    const val RECOVER = "recover"
    const val INVITE = "invite"
    const val HISTORY = "history"
    const val SETTINGS = "settings"
    const val PHONE = "phone"
    const val APPS = "apps"
    const val DEVICE = "device/"
}

internal val SETTINGS_SCREENS = listOf(Screens.SETTINGS, Screens.PHONE, Screens.APPS)

/** Where the way back leads. */
internal fun parent(screen: String) =
    when (screen) {
        Screens.PHONE -> Screens.SETTINGS
        Screens.APPS -> Screens.PHONE
        Screens.CREATE, Screens.CREATE_LOCAL -> Screens.WAY
        else -> Screens.HOME
    }
