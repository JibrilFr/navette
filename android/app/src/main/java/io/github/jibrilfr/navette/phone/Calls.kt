package io.github.jibrilfr.navette.phone

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.telephony.PhoneStateListener
import android.telephony.TelephonyCallback
import android.telephony.TelephonyManager
import androidx.annotation.RequiresApi
import androidx.core.content.ContextCompat

/** Tells when a call starts and ends, never who calls. */
class Calls(
    private val context: Context,
    private val onCall: (isActive: Boolean) -> Unit,
) {
    private val telephony = context.getSystemService(TelephonyManager::class.java)

    @Volatile
    var isActive = false
        private set
    private var stop: (() -> Unit)? = null

    @Synchronized
    fun listen(isWanted: Boolean) {
        val canListen = isWanted && isAllowed(context) && telephony != null
        if (canListen == (stop != null)) return
        stop?.invoke()
        stop = null
        if (canListen) {
            stop = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) register() else registerOld()
        } else {
            changed(TelephonyManager.CALL_STATE_IDLE)
        }
    }

    @Synchronized
    internal fun changed(state: Int) {
        val isNow = state != TelephonyManager.CALL_STATE_IDLE
        // The first state comes at once: usually, nobody calls.
        if (isNow == isActive) return
        isActive = isNow
        onCall(isNow)
    }

    @RequiresApi(Build.VERSION_CODES.S)
    private fun register(): () -> Unit {
        val callback =
            object : TelephonyCallback(), TelephonyCallback.CallStateListener {
                override fun onCallStateChanged(state: Int) = changed(state)
            }
        telephony.registerTelephonyCallback(context.mainExecutor, callback)
        return { telephony.unregisterTelephonyCallback(callback) }
    }

    /** Before Android 12. The listener must be made on a thread that has a queue. */
    @Suppress("DEPRECATION")
    @SuppressLint("MissingPermission")
    private fun registerOld(): () -> Unit {
        var listener: PhoneStateListener? = null
        val main = Handler(Looper.getMainLooper())
        main.post {
            listener =
                object : PhoneStateListener() {
                    @Deprecated("Deprecated in Java")
                    override fun onCallStateChanged(
                        state: Int,
                        phoneNumber: String?,
                    ) = changed(state)
                }
            telephony.listen(listener, PhoneStateListener.LISTEN_CALL_STATE)
        }
        return { main.post { telephony.listen(listener, PhoneStateListener.LISTEN_NONE) } }
    }

    companion object {
        const val PERMISSION = Manifest.permission.READ_PHONE_STATE

        fun isAllowed(context: Context) =
            ContextCompat.checkSelfPermission(context, PERMISSION) == PackageManager.PERMISSION_GRANTED
    }
}
