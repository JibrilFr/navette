package io.github.jibrilfr.navette.updates

import android.content.Context
import androidx.core.content.edit
import io.github.jibrilfr.navette.core.Update

/** Keeps what is [Remembered] in the preferences of the app. [version] is the one of this app. */
class PreferencesMemory(
    context: Context,
    version: String,
) : UpdateMemory {
    private val kept = context.getSharedPreferences("updates", Context.MODE_PRIVATE)

    override var remembered: Remembered
        get() =
            Remembered(
                kept.getLong(CHECKED_AT, 0),
                found(),
                kept.getBoolean(CLOSED, false),
                kept.getBoolean(AUTOMATIC, true),
                kept.getString(TOLD, null),
                kept.getLong(LEFT_AT, 0),
                kept.getString(INSTALLING, null),
            )
        set(value) =
            kept.edit {
                putLong(CHECKED_AT, value.checkedAt)
                putString(VERSION, value.found?.version)
                putString(ADDRESS, value.found?.address)
                putLong(LENGTH, value.found?.length?.toLong() ?: 0)
                putString(HASH, value.found?.hash)
                putBoolean(CLOSED, value.isClosed)
                putBoolean(AUTOMATIC, value.isAutomatic)
                putString(TOLD, value.told)
                putLong(LEFT_AT, value.leftAt)
                putString(INSTALLING, value.installing)
            }

    init {
        if (kept.getString(BY, version) != version) remembered = remembered.afterUpdate()
        kept.edit { putString(BY, version) }
    }

    private fun found(): Update? =
        kept.getString(VERSION, null)?.let { version ->
            val (address, hash) = listOf(ADDRESS, HASH).map { kept.getString(it, null).orEmpty() }
            Update(version, address, kept.getLong(LENGTH, 0).toULong(), hash)
        }

    private companion object {
        const val BY = "by"
        const val CHECKED_AT = "checked-at"
        const val VERSION = "version"
        const val ADDRESS = "address"
        const val LENGTH = "length"
        const val HASH = "hash"
        const val CLOSED = "closed"
        const val AUTOMATIC = "automatic"
        const val TOLD = "told"
        const val LEFT_AT = "left-at"
        const val INSTALLING = "installing"
    }
}
