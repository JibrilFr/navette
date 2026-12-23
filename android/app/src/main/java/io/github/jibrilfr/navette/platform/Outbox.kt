package io.github.jibrilfr.navette.platform

import android.app.Application
import android.net.Uri
import android.system.ErrnoException
import android.system.OsConstants
import android.util.Log
import android.widget.Toast
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.Failure
import io.github.jibrilfr.navette.core.OutgoingFile
import io.github.jibrilfr.navette.nameOf
import io.github.jibrilfr.navette.outcome
import io.github.jibrilfr.navette.ui.message
import io.github.jibrilfr.navette.ui.names
import io.github.jibrilfr.navette.ui.read
import io.github.jibrilfr.navette.ui.sentence
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import java.io.File
import java.io.IOException
import kotlin.time.Duration

/** Sends files. It goes on when the person leaves the screen where they asked. */
class Outbox(
    private val app: Application,
    private val session: Session,
) {
    val copies = Copies()

    /**
     * Sends these files. They are opened before this returns: Android can then take back the right to read them.
     * One that fails does not stop the others.
     */
    suspend fun send(
        files: List<Uri>,
        devices: List<Device>,
    ): Deferred<Departure> {
        val opened = withContext(Dispatchers.IO) { OutgoingFiles.open(app, files) }
        return session.scope.async(Dispatchers.IO) {
            val names = devices.map(Device::name)
            opened.fold(Departure()) { sum, file -> sum + sendOne(file.name, names) { copyAndSend(file, devices) } }
        }
    }

    /**
     * Waits for what was sent, but not longer than [limit]. If the person does not wait until the end, a notification
     * tells what did not leave.
     */
    suspend fun await(
        sending: Deferred<Departure>,
        limit: Duration = Duration.INFINITE,
    ): Departure? {
        var departure: Departure? = null
        try {
            departure = withTimeoutOrNull(limit) { sending.await() }
        } catch (left: CancellationException) {
            tellLater(sending)
            throw left
        }
        if (departure == null) tellLater(sending)
        return departure
    }

    /** Sends a photo to the computer that asked for it, then erases it: this app keeps none. */
    fun sendPhoto(
        photo: File,
        device: String,
    ) {
        session.scope.launch(Dispatchers.IO) {
            val names = listOf(session.nameOf(device))
            val departure =
                sendOne(photo.name, names) {
                    try {
                        depart(OutgoingFile(photo.path, photo.name, "image/jpeg"), listOf(device), names)
                    } finally {
                        photo.delete()
                    }
                }
            if (departure.unsent.isNotEmpty()) ProblemNotifications.notSent(app, departure.unsent)
            val said = session.outcome(departure.exchanges).sentence()?.let(app.resources::read) ?: return@launch
            withContext(Dispatchers.Main) { Toast.makeText(app, said, Toast.LENGTH_LONG).show() }
        }
    }

    /** Stops a transfer, wherever it is. */
    suspend fun cancel(transfer: String) {
        if (copies.stop(transfer)) return
        try {
            session.ask { it.cancel(transfer) }
        } catch (failure: Failure) {
            // It ended meanwhile.
            Log.w("Navette", "not cancelled: ${failure::class.simpleName}")
        }
    }

    private fun tellLater(sending: Deferred<Departure>) {
        session.scope.launch { ProblemNotifications.notSent(app, sending.await().unsent) }
    }

    private suspend fun sendOne(
        name: String,
        devices: List<String>,
        leave: suspend () -> Departure,
    ): Departure {
        val unsent = { reason: Int -> Departure(unsent = listOf(Unsent(name, devices, reason))) }
        return try {
            leave()
        } catch (failure: Failure) {
            unsent(failure.message())
        } catch (problem: IOException) {
            Log.w("Navette", "file not copied: ${problem::class.simpleName}")
            unsent(if (problem.isStorageFull()) R.string.problem_storage else R.string.file_unreadable)
        } catch (_: StoppedByPerson) {
            // They know.
            Departure()
        }
    }

    private suspend fun copyAndSend(
        file: OutgoingFiles.Opened,
        devices: List<Device>,
    ): Departure {
        val ids = devices.map(Device::id)
        val names = devices.map(Device::name)
        val limit = session.ask { it.maxFileLen(ids) }.toLong()
        if ((file.length ?: 0) > limit) throw Failure.TooLarge()
        val input = file.input ?: throw IOException("not opened")
        val copy = OutgoingFiles.newCopy(app)
        try {
            input.use { from ->
                copy.outputStream().use { to ->
                    // One more byte is enough for the core to say that it is too large.
                    copies.copy(file, app.resources.names(names), from, to, limit + 1)
                }
            }
            return depart(OutgoingFile(copy.path, file.name, file.type), ids, names)
        } finally {
            copy.delete()
        }
    }

    private suspend fun depart(
        file: OutgoingFile,
        devices: List<String>,
        names: List<String>,
    ): Departure {
        val sent = session.ask { it.sendFiles(listOf(file), devices) }
        return Departure(sent.exchanges, sent.failed.map { Unsent(it.name, names, it.failure.message()) })
    }
}

internal fun IOException.isStorageFull() = (cause as? ErrnoException)?.errno == OsConstants.ENOSPC
