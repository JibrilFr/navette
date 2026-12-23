package io.github.jibrilfr.navette.platform

import android.annotation.SuppressLint
import android.app.PendingIntent
import android.content.ComponentName
import android.content.Context
import android.os.Build
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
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
        fun refresh(context: Context) {
            // Refused in some work profiles.
            runCatching { requestListeningState(context, ComponentName(context, SendTile::class.java)) }
        }
    }
}
