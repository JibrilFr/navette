package io.github.jibrilfr.navette.updates

import android.content.Context
import io.github.jibrilfr.navette.BuildConfig
import io.github.jibrilfr.navette.core.Failure
import io.github.jibrilfr.navette.core.Update
import java.io.File

/**
 * A version that a developer puts in the files of a development build, to try the update without publishing anything:
 * `test-update.txt` has its number, and `test-update.apk` is the app itself.
 */
class TestSource private constructor(
    private val number: File,
    private val app: File,
) : UpdateSource {
    override val isAutomatic = true

    override fun check(): Update? {
        val version = number.readText().trim()
        if (version == BuildConfig.VERSION_NAME) return null
        return Update(version, "", app.length().toULong(), "")
    }

    override fun download(
        update: Update,
        path: String,
        onProgress: (done: ULong) -> Boolean,
    ) {
        if (!app.exists()) throw Failure.Unreachable()
        val part = ByteArray((app.length() / STEPS).toInt() + 1)
        app.inputStream().use { input ->
            File(path).outputStream().use { output ->
                var done = 0uL
                while (true) {
                    val count = input.read(part)
                    if (count < 0) return
                    output.write(part, 0, count)
                    done += count.toULong()
                    if (!onProgress(done)) throw Failure.Cancelled()
                    // As slow as a real download.
                    Thread.sleep(PAUSE)
                }
            }
        }
    }

    companion object {
        private const val STEPS = 50
        private const val PAUSE = 100L

        fun find(context: Context): UpdateSource? {
            val number = File(context.filesDir, "test-update.txt")
            val app = File(context.filesDir, "test-update.apk")
            return if (BuildConfig.DEBUG && number.exists()) TestSource(number, app) else null
        }
    }
}
