package io.github.jibrilfr.navette.updates

import io.github.jibrilfr.navette.BuildConfig
import io.github.jibrilfr.navette.core.DownloadProgress
import io.github.jibrilfr.navette.core.Update
import io.github.jibrilfr.navette.core.checkUpdate
import io.github.jibrilfr.navette.core.downloadUpdate

/** What was published on GitHub. */
object GitHubSource : UpdateSource {
    /** A development build has another name and another signature: it could not be replaced. */
    override val isAutomatic = !BuildConfig.DEBUG

    override fun check(): Update? = checkUpdate(BuildConfig.VERSION_NAME)

    override fun download(
        update: Update,
        path: String,
        onProgress: (done: ULong) -> Boolean,
    ) = downloadUpdate(
        update,
        path,
        object : DownloadProgress {
            override fun onBytes(done: ULong) = onProgress(done)
        },
    )
}
