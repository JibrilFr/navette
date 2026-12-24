package io.github.jibrilfr.navette.platform

import android.app.ActivityManager
import android.app.KeyguardManager
import android.content.Context
import android.os.PowerManager

/** Whether the person sees a screen of this app. Its service alone does not count. */
internal fun isAppVisible(): Boolean {
    val process = ActivityManager.RunningAppProcessInfo().also(ActivityManager::getMyMemoryState)
    return process.importance <= ActivityManager.RunningAppProcessInfo.IMPORTANCE_FOREGROUND
}

/** Whether the phone is on and unlocked. */
internal fun isPhoneInUse(context: Context): Boolean =
    context.getSystemService(PowerManager::class.java).isInteractive &&
        !context.getSystemService(KeyguardManager::class.java).isKeyguardLocked
