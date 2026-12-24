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
import kotlinx.coroutines.CompletableDeferred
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
    private val unfinished = Unfinished(File(app.noBackupFilesDir, "unfinished"))

    /** Says which files did not leave before Android stopped the app. It comes first when the app starts. */
    fun tellInterrupted() = ProblemNotifications.notSent(app, unfinished.take())

    /**
     * Sends these files. They are opened before this returns: Android can then take back the right to read them.
     * One that fails does not stop the others.
     */
    suspend fun send(
        files: List<Uri>,
        devices: List<Device>,
    ): Deferred<Departure> {
        val isOpened = CompletableDeferred<Unit>()
        val sending =
            session.scope.async(Dispatchers.IO) {
                val waiting =
                    try {
                        awake(app) { open(files, devices.map(Device::name)) }
                    } finally {
                        isOpened.complete(Unit)
                    }
                sendAll(waiting, devices)
            }
        try {
            isOpened.await()
        } catch (left: CancellationException) {
            tellLater(sending)
            throw left
        }
        return sending
    }

    /** All of them are noted first: opening a file can take long, if it is not on the phone. */
    private fun open(
        files: List<Uri>,
        devices: List<String>,
    ): List<Waiting> =
        files
            .map { OutgoingFiles.describe(app, it) }
            .map { it to unfinished.note(it.name, devices) }
            .map { (file, noted) -> Waiting(OutgoingFiles.open(app, file), noted) }

    private suspend fun sendAll(
        waiting: List<Waiting>,
        devices: List<Device>,
    ): Departure {
        val names = devices.map(Device::name)
        val departure =
            waiting.fold(Departure()) { sum, (file, noted) ->
                val one = sendOne(file.name, names) { awake(app) { copyAndSend(file, devices) } }
                // What did not leave is only told at the end.
                if (one.unsent.isEmpty()) unfinished.forget(noted)
                sum + one
            }
        waiting.forEach { unfinished.forget(it.noted) }
        return departure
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
            val noted = unfinished.note(photo.name, names)
            val departure =
                sendOne(photo.name, names) {
                    try {
                        depart(OutgoingFile(photo.path, photo.name, "image/jpeg"), listOf(device), names)
                    } finally {
                        photo.delete()
                    }
                }
            unfinished.forget(noted)
            if (departure.unsent.isNotEmpty()) ProblemNotifications.notSent(app, departure.unsent)
            val said = session.outcome(departure.exchanges).sentence()?.let(app.resources::read) ?: return@launch
            withContext(Dispatchers.Main) { Toast.makeText(app, said, Toast.LENGTH_LONG).show() }
        }
    }

    /** Stops a transfer, wherever it is. Returns false if it could not: it goes on, or it ended meanwhile. */
    suspend fun cancel(transfer: String): Boolean {
        if (Copies.isCopy(transfer)) return copies.stop(transfer)
        return try {
            session.ask { it.cancel(transfer) }
            true
        } catch (failure: Failure) {
            Log.w("Navette", "not cancelled: ${failure::class.simpleName}")
            false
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

    /** A file that did not leave yet, and where that is [noted]. */
    private data class Waiting(
        val file: OutgoingFiles.Opened,
        val noted: File?,
    )
}

internal fun IOException.isStorageFull() = (cause as? ErrnoException)?.errno == OsConstants.ENOSPC
