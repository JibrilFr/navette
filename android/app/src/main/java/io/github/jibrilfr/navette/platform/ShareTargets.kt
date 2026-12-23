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

    /** The shortcut that sends to every device: no device has this identifier. */
    const val ALL = "all"

    fun update(
        context: Context,
        devices: List<Device>,
    ) {
        val others = devices.filterNot(Device::isThis)
        val all =
            shortcut(context, ALL, context.getString(R.string.share_with_all), R.drawable.ic_stat_navette)
                .takeIf { others.size > 1 }
        val named = others.filter { it.name.isNotEmpty() }.map { shortcut(context, it.id, it.name, icon(it.kind)) }
        val limit = ShortcutManagerCompat.getMaxShortcutCountPerActivity(context)
        val shortcuts = (listOfNotNull(all) + named).take(limit)
        val kept = shortcuts.map(ShortcutInfoCompat::getId).toSet()
        val old = ShortcutManagerCompat.getDynamicShortcuts(context).map(ShortcutInfoCompat::getId) - kept
        ShortcutManagerCompat.removeLongLivedShortcuts(context, old)
        ShortcutManagerCompat.setDynamicShortcuts(context, shortcuts)
        // Android ranks higher what is said to be used: a device that was just linked is likely to be.
        shortcuts.forEach { ShortcutManagerCompat.reportShortcutUsed(context, it.id) }
    }

    private fun shortcut(
        context: Context,
        id: String,
        label: String,
        @DrawableRes icon: Int,
    ) = ShortcutInfoCompat
        .Builder(context, id)
        .setShortLabel(label)
        .setIcon(IconCompat.createWithResource(context, icon))
        .setCategories(setOf(CATEGORY))
        .setLongLived(true)
        // From the home screen of the phone. The share menu opens [ShareActivity] instead.
        .setIntent(Intent(context, MainActivity::class.java).setAction(Intent.ACTION_MAIN))
        .build()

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
