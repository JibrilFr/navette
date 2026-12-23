package io.github.jibrilfr.navette.platform

import android.content.Context
import android.content.Intent
import androidx.annotation.DrawableRes
import androidx.core.content.pm.ShortcutInfoCompat
import androidx.core.content.pm.ShortcutManagerCompat
import androidx.core.graphics.drawable.IconCompat
import io.github.jibrilfr.navette.MainActivity
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.DeviceKind

/** Shows each device directly in the share menu of Android. */
object ShareTargets {
    private const val CATEGORY = "io.github.jibrilfr.navette.category.DEVICE"

    fun update(
        context: Context,
        devices: List<Device>,
    ) {
        val shortcuts =
            devices
                .filter { !it.isThis && it.name.isNotEmpty() }
                .take(ShortcutManagerCompat.getMaxShortcutCountPerActivity(context))
                .map {
                    ShortcutInfoCompat
                        .Builder(context, it.id)
                        .setShortLabel(it.name)
                        .setIcon(IconCompat.createWithResource(context, icon(it.kind)))
                        .setCategories(setOf(CATEGORY))
                        .setLongLived(true)
                        // From the home screen of the phone. The share menu opens [ShareActivity] instead.
                        .setIntent(Intent(context, MainActivity::class.java).setAction(Intent.ACTION_MAIN))
                        .build()
                }
        val kept = shortcuts.map(ShortcutInfoCompat::getId).toSet()
        val old = ShortcutManagerCompat.getDynamicShortcuts(context).map(ShortcutInfoCompat::getId) - kept
        ShortcutManagerCompat.removeLongLivedShortcuts(context, old)
        ShortcutManagerCompat.setDynamicShortcuts(context, shortcuts)
    }

    @DrawableRes
    fun icon(kind: DeviceKind): Int =
        when (kind) {
            DeviceKind.PHONE -> R.drawable.ic_phone
            DeviceKind.TABLET -> R.drawable.ic_tablet
            DeviceKind.LAPTOP -> R.drawable.ic_laptop
            DeviceKind.DESKTOP -> R.drawable.ic_desktop
            DeviceKind.OTHER -> R.drawable.ic_device
        }
}
