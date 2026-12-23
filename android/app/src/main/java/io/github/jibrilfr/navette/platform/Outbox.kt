package io.github.jibrilfr.navette.platform

import android.app.Application
import android.net.Uri
import android.system.ErrnoException
import android.system.OsConstants
import android.util.Log
import androidx.annotation.StringRes
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.Failure
import io.github.jibrilfr.navette.core.OutgoingFile
import io.github.jibrilfr.navette.ui.message
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import java.io.IOException
import kotlin.time.Duration

/** A file that did not leave, and why. */
data class Unsent(
    val name: String,
    @StringRes val reason: Int,
)

/** What became of files to send. */
data class Departure(
    /** The exchanges of those that left. */
    val exchanges: List<String> = emptyList(),
    val unsent: List<Unsent> = emptyList(),
) {
    operator fun plus(other: Departure) = Departure(exchanges + other.exchanges, unsent + other.unsent)
}

/** Sends files. It goes on when the person leaves the screen where they asked. */
class Outbox(
    private val app: Application,
    private val session: Session,
) {
    /**
     * Sends these files. They are opened before this returns: Android can then take back the right to read them.
     * One that fails does not stop the others.
     */
    suspend fun send(
        files: List<Uri>,
        devices: List<Device>,
    ): Deferred<Departure> {
        val opened = withContext(Dispatchers.IO) { OutgoingFiles.open(app, files) }
        val ids = devices.map(Device::id)
        return session.scope.async(Dispatchers.IO) {
            opened.fold(Departure()) { sum, file -> sum + sendOne(file, ids) }
        }
    }

    /**
     * Waits for what was sent, but not longer than [limit]. If the person does not wait until the end, a notification
     * tells what did not leave.
     */
    suspend fun await(
        sending: Deferred<Departure>,
        devices: List<Device>,
        limit: Duration = Duration.INFINITE,
    ): Departure? {
        var departure: Departure? = null
        try {
            departure = withTimeoutOrNull(limit) { sending.await() }
        } catch (left: CancellationException) {
            tellLater(sending, devices)
            throw left
        }
        if (departure == null) tellLater(sending, devices)
        return departure
    }

    private fun tellLater(
        sending: Deferred<Departure>,
        devices: List<Device>,
    ) {
        session.scope.launch { ProblemNotifications.notSent(app, sending.await().unsent, devices.map(Device::name)) }
    }

    private suspend fun sendOne(
        file: OutgoingFiles.Opened,
        devices: List<String>,
    ): Departure {
        val copy = OutgoingFiles.newCopy(app)
        val reason =
            try {
                val limit = session.ask { it.maxFileLen(devices) }.toLong()
                val input = file.input ?: throw IOException("not opened")
                // One more byte is enough for the core to say that it is too large.
                input.use { from -> copy.outputStream().use { from.copyAtMost(it, limit + 1) } }
                val outgoing = OutgoingFile(copy.path, file.name, file.type)
                val sent = session.ask { it.sendFiles(listOf(outgoing), devices) }
                return Departure(sent.exchanges, sent.failed.map { Unsent(it.name, it.failure.message()) })
            } catch (failure: Failure) {
                failure.message()
            } catch (problem: IOException) {
                Log.w("Navette", "file not copied: ${problem::class.simpleName}")
                if (problem.isStorageFull()) R.string.problem_storage else R.string.file_unreadable
            } finally {
                copy.delete()
            }
        return Departure(unsent = listOf(Unsent(file.name, reason)))
    }
}

internal fun IOException.isStorageFull() = (cause as? ErrnoException)?.errno == OsConstants.ENOSPC
