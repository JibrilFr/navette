package io.github.jibrilfr.navette.platform

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.net.wifi.WifiManager
import android.os.Build
import androidx.core.content.ContextCompat
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlin.time.Duration.Companion.minutes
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

    /**
     * Listens again from time to time while a device is missing: it may have come back on the same network, which says
     * nothing to this one.
     */
    suspend fun listenWhile(
        context: Context,
        isDeviceMissing: Flow<Boolean>,
    ) = isDeviceMissing.distinctUntilChanged().collectLatest { isMissing ->
        var pause = FIRST_PAUSE
        while (isMissing) {
            listen(context)
            delay(pause)
            pause = minOf(pause * 2, LAST_PAUSE)
        }
    }

    private val LISTENING = 30.seconds
    private val FIRST_PAUSE = 2.minutes
    private val LAST_PAUSE = 30.minutes
}
