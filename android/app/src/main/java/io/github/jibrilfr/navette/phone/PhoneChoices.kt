package io.github.jibrilfr.navette.phone

import android.content.Context
import android.content.SharedPreferences
import androidx.core.content.edit
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** What the person allowed this phone to do with their computers. Everything is off at first. */
data class PhoneChoices(
    val tellsCalls: Boolean = false,
    val canRing: Boolean = false,
    val sharesNotifications: Boolean = false,
    /** What happens to the apps that the person did not choose, or installs later. */
    val sharesNewApps: Boolean = false,
    /** The apps that the person turned on or off. */
    val apps: Map<String, Boolean> = emptyMap(),
) {
    fun shares(app: String) = sharesNotifications && isOn(app)

    fun isOn(app: String) = apps[app] ?: sharesNewApps
}

/** Keeps the [PhoneChoices]. */
class PhoneChoicesStore(
    context: Context,
) {
    private val stored = context.getSharedPreferences("phone", Context.MODE_PRIVATE)
    private val mutableChoices = MutableStateFlow(read(stored))

    val choices: StateFlow<PhoneChoices> = mutableChoices.asStateFlow()

    @Synchronized
    fun change(change: (PhoneChoices) -> PhoneChoices) {
        val choices = change(mutableChoices.value)
        stored.edit {
            putBoolean(CALLS, choices.tellsCalls)
            putBoolean(RING, choices.canRing)
            putBoolean(NOTIFICATIONS, choices.sharesNotifications)
            putBoolean(NEW_APPS, choices.sharesNewApps)
            putStringSet(ON, choices.apps.filterValues { it }.keys)
            putStringSet(OFF, choices.apps.filterValues { !it }.keys)
        }
        mutableChoices.value = choices
    }

    private companion object {
        const val CALLS = "calls"
        const val RING = "ring"
        const val NOTIFICATIONS = "notifications"
        const val NEW_APPS = "new_apps"
        const val ON = "apps_on"
        const val OFF = "apps_off"

        fun read(stored: SharedPreferences): PhoneChoices {
            fun apps(name: String) = stored.getStringSet(name, null).orEmpty()
            return PhoneChoices(
                stored.getBoolean(CALLS, false),
                stored.getBoolean(RING, false),
                stored.getBoolean(NOTIFICATIONS, false),
                stored.getBoolean(NEW_APPS, false),
                apps(ON).associateWith { true } + apps(OFF).associateWith { false },
            )
        }
    }
}
