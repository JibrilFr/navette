package io.github.jibrilfr.navette.platform

import android.annotation.SuppressLint
import android.app.PendingIntent
import android.app.StatusBarManager
import android.content.ComponentName
import android.content.Context
import android.graphics.drawable.Icon
import android.os.Build
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import androidx.annotation.RequiresApi
import io.github.jibrilfr.navette.NavetteApp
import io.github.jibrilfr.navette.R

/** The tile of the quick settings: it sends the clipboard, and is lit when the phone is connected. */
class SendTile : TileService() {
    override fun onStartListening() {
        val isConnected = (application as NavetteApp).session.isConnected
        qsTile?.apply {
            state = if (isConnected) Tile.STATE_ACTIVE else Tile.STATE_INACTIVE
            label = application.getString(R.string.send_clipboard)
            subtitle = application.getString(if (isConnected) R.string.connected else R.string.not_connected)
            updateTile()
        }
    }

    @SuppressLint("StartActivityAndCollapseDeprecated")
    override fun onClick() {
        // A tile cannot read the clipboard: an activity without anything to see does it.
        val intent = SendActivity.intent(this)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            startActivityAndCollapse(PendingIntent.getActivity(this, 0, intent, PendingIntent.FLAG_IMMUTABLE))
        } else {
            @Suppress("DEPRECATION")
            startActivityAndCollapse(intent)
        }
    }

    companion object {
        /** Android asks the person. [onAdd] is also called if the tile was already there. */
        @RequiresApi(Build.VERSION_CODES.TIRAMISU)
        fun offer(
            context: Context,
            onAdd: () -> Unit,
        ) {
            val bar = context.getSystemService(StatusBarManager::class.java)
            val tile = ComponentName(context, SendTile::class.java)
            val icon = Icon.createWithResource(context, R.drawable.ic_stat_navette)
            bar.requestAddTileService(tile, context.getString(R.string.send_clipboard), icon, context.mainExecutor) {
                val added = StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_ADDED
                if (it == added || it == StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_ALREADY_ADDED) onAdd()
            }
        }

        fun refresh(context: Context) {
            // Refused in some work profiles.
            runCatching { requestListeningState(context, ComponentName(context, SendTile::class.java)) }
        }
    }
}
