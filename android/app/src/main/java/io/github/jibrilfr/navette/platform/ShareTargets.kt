package io.github.jibrilfr.navette.platform

import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Color
import androidx.annotation.DrawableRes
import androidx.core.content.ContextCompat
import androidx.core.content.edit
import androidx.core.content.pm.ShortcutInfoCompat
import androidx.core.content.pm.ShortcutManagerCompat
import androidx.core.graphics.applyCanvas
import androidx.core.graphics.createBitmap
import androidx.core.graphics.drawable.IconCompat
import io.github.jibrilfr.navette.MainActivity
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.DeviceKind
import java.util.UUID

/** Shows each device directly in the share menu of Android, and what a long press on the icon of the app offers. */
object ShareTargets {
    private const val CATEGORY = "io.github.jibrilfr.navette.category.DEVICE"

    private const val ALL = "all"
    private const val CLIPBOARD = "send-clipboard"

    /**
     * The shortcut that sends to every device. Any app can open [ShareActivity] as if this shortcut was chosen: it is
     * random, so that none of them can name it.
     */
    @Synchronized
    fun all(context: Context): String {
        val kept = context.getSharedPreferences("share-targets", Context.MODE_PRIVATE)
        return kept.getString(ALL, null) ?: UUID.randomUUID().toString().also { kept.edit { putString(ALL, it) } }
    }

    fun update(
        context: Context,
        devices: List<Device>,
    ) {
        val others = devices.filterNot(Device::isThis)
        val all =
            shortcut(context, all(context), context.getString(R.string.share_with_all), R.drawable.ic_stat_navette)
                .takeIf { others.size > 1 }
        val named = others.filter { it.name.isNotEmpty() }.map { shortcut(context, it.id, it.name, icon(it.kind)) }
        val limit = ShortcutManagerCompat.getMaxShortcutCountPerActivity(context)
        // Without another device, there is nobody to send the clipboard to.
        val clipboard = clipboard(context).takeIf { others.isNotEmpty() }
        val targets = (listOfNotNull(all) + named).take(limit - 1)
        val shortcuts = listOfNotNull(clipboard) + targets
        val kept = shortcuts.map(ShortcutInfoCompat::getId).toSet()
        val old = ShortcutManagerCompat.getDynamicShortcuts(context).map(ShortcutInfoCompat::getId) - kept
        ShortcutManagerCompat.removeLongLivedShortcuts(context, old)
        ShortcutManagerCompat.setDynamicShortcuts(context, shortcuts)
        // Android ranks higher what is said to be used: a device that was just linked is likely to be.
        targets.forEach { ShortcutManagerCompat.reportShortcutUsed(context, it.id) }
    }

    /** It has no category: the share menu does not show it. Android opens [SendActivity] in the name of this app. */
    private fun clipboard(context: Context) =
        ShortcutInfoCompat
            .Builder(context, CLIPBOARD)
            .setShortLabel(context.getString(R.string.send_clipboard))
            .setIcon(IconCompat.createWithAdaptiveBitmap(onDawn(context, R.drawable.ic_copy)))
            .setIntent(SendActivity.intent(context).setAction(Intent.ACTION_VIEW))
            .setRank(0)
            .build()

    private fun shortcut(
        context: Context,
        id: String,
        label: String,
        @DrawableRes icon: Int,
    ) = ShortcutInfoCompat
        .Builder(context, id)
        .setShortLabel(label)
        .setIcon(IconCompat.createWithAdaptiveBitmap(onDawn(context, icon)))
        .setCategories(setOf(CATEGORY))
        .setLongLived(true)
        .setRank(1)
        // From the home screen of the phone. The share menu opens [ShareActivity] instead.
        .setIntent(Intent(context, MainActivity::class.java).setAction(Intent.ACTION_MAIN))
        .build()

    /** Android shows it as it is, over a light or a dark menu: it brings its own background. */
    private fun onDawn(
        context: Context,
        @DrawableRes icon: Int,
    ): Bitmap {
        val side = context.resources.getDimensionPixelSize(R.dimen.share_icon)
        val glyph = (side * GLYPH).toInt()
        val start = (side - glyph) / 2
        return createBitmap(side, side).applyCanvas {
            ContextCompat.getDrawable(context, R.drawable.share_background)?.run {
                setBounds(0, 0, side, side)
                draw(this@applyCanvas)
            }
            ContextCompat.getDrawable(context, icon)?.mutate()?.run {
                setTint(Color.WHITE)
                setBounds(start, start, start + glyph, start + glyph)
                draw(this@applyCanvas)
            }
        }
    }

    /** Android may cut a third of the icon away. */
    private const val GLYPH = .36f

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
