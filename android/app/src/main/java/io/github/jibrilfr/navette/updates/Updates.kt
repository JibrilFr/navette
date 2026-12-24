package io.github.jibrilfr.navette.updates

import io.github.jibrilfr.navette.core.Failure
import io.github.jibrilfr.navette.core.Update

/** What the person sees of the new versions of Navette. */
data class Updates(
    val found: Update? = null,
    /** The person closed the banner. */
    val isClosed: Boolean = false,
    /** Whether Navette looks by itself. */
    val isAutomatic: Boolean = true,
    val step: Step = Step.Ready,
    val check: Check = Check.None,
) {
    val isAnnounced get() = found != null && !isClosed
}

/** How far the installation is. */
sealed interface Step {
    data object Ready : Step

    /** Android must allow it first. */
    data object NeedsRight : Step

    data class Downloading(
        val percent: Int,
    ) : Step

    data object Installing : Step

    /** Without a [failure], it is Android that refused. */
    data class Failed(
        val failure: Failure?,
    ) : Step

    /** It goes on by itself. */
    val isBusy get() = this is Downloading || this == Installing
}

/** What the person asked in the settings. */
sealed interface Check {
    data object None : Check

    data object Running : Check

    data object UpToDate : Check

    data class Failed(
        val failure: Failure,
    ) : Check
}

/** What is remembered, even if the app is stopped. */
data class Remembered(
    /** When GitHub last answered. */
    val checkedAt: Long = 0,
    val found: Update? = null,
    val isClosed: Boolean = false,
    val isAutomatic: Boolean = true,
    /** The last version that the person was told about. */
    val told: String? = null,
    /** When the person left for the settings of Android, to allow the installation. */
    val leftAt: Long = 0,
    /** The version that is being installed: it can then say that it is there. */
    val installing: String? = null,
)

/** Another version of the app remembers what it needs: what this one had found is behind. */
internal fun Remembered.afterUpdate() = copy(checkedAt = 0, found = null, isClosed = false, leftAt = 0)

internal fun percent(
    done: ULong,
    length: ULong,
): Int = if (length == 0uL) 0 else (done * FULL / length).coerceAtMost(FULL).toInt()

private const val FULL = 100uL

/** Where the new versions come from. Its functions wait for the network. */
interface UpdateSource {
    /** Whether it makes sense to ask it without the person. */
    val isAutomatic: Boolean

    fun check(): Update?

    /** [onProgress] is given how many bytes are there, and returns false to stop. */
    fun download(
        update: Update,
        path: String,
        onProgress: (done: ULong) -> Boolean,
    )
}

/** Keeps what is [Remembered]. */
interface UpdateMemory {
    var remembered: Remembered
}

/** What Android does for the updates. */
interface UpdateDevice {
    /** Where the file goes until it is installed. */
    val path: String

    /** The version of this app. */
    val version: String

    val notices: UpdateNotices

    /** Whether the person looks at the app. */
    fun isVisible(): Boolean

    fun canInstall(): Boolean

    /** Opens the settings of Android where the person can allow it. */
    fun askToInstall()

    /** Gives the file to Android, then forgets it. The answer comes later: see [UpdateInstallation.refused]. */
    fun install()

    /** Shows again the question of Android, if it waits for an answer. */
    fun showQuestion()

    fun erase()
}

/** Tells about the versions when nobody looks at the app. */
interface UpdateNotices {
    fun found(version: String)

    fun installed(version: String)

    /** The person knows. */
    fun hide()
}
