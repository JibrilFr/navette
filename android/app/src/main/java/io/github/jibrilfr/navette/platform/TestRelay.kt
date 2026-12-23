package io.github.jibrilfr.navette.platform

import android.content.Context
import io.github.jibrilfr.navette.BuildConfig
import java.io.File

/** A relay that runs on the computer of a developer. Its certificate is only read by a development build. */
object TestRelay {
    fun certificate(context: Context): ByteArray? =
        File(context.filesDir, "test-relay.pem").takeIf { BuildConfig.DEBUG && it.exists() }?.readBytes()
}
