package io.github.jibrilfr.navette.platform

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.net.wifi.WifiManager
import android.os.Build
import androidx.core.content.ContextCompat
import kotlinx.coroutines.delay
import kotlin.time.Duration.Companion.seconds

/** What Android asks for before the devices around can be found. */
object LocalNetwork {
    /** The permission to ask, on the versions of Android that have it. */
    val permission: String?
        get() =
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.CINNAMON_BUN) {
                Manifest.permission.ACCESS_LOCAL_NETWORK
            } else {
                null
            }

    fun isAllowed(context: Context): Boolean {
        val permission = permission ?: return true
        return ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED
    }

    /**
     * Lets the announcements of the other devices in for a moment. The Wi-Fi ignores them the rest of the time, to save
     * the battery: devices that are already connected do not need them.
     */
    suspend fun listen(context: Context) {
        val wifi = context.getSystemService(WifiManager::class.java) ?: return
        val lock = wifi.createMulticastLock("navette")
        lock.setReferenceCounted(false)
        lock.acquire()
        try {
            delay(LISTENING)
        } finally {
            lock.release()
        }
    }

    private val LISTENING = 30.seconds
}
