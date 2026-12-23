package io.github.jibrilfr.navette.platform

import android.app.PendingIntent
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.provider.MediaStore
import androidx.core.app.NotificationCompat
import androidx.core.content.FileProvider
import androidx.core.net.toUri
import io.github.jibrilfr.navette.R
import java.io.File
import java.time.LocalDateTime
import java.time.format.DateTimeFormatter

internal enum class Shot {
    TAKEN,
    EMPTY,

    /** The person did not want to take it. */
    GIVEN_UP,
}

/** The photos that a computer asks for. Nothing is taken unless the person does it. */
object Photos {
    private const val PHOTO_ID = 11

    /** In milliseconds. Later, nobody waits for it anymore. */
    private const val WAITED = 10 * 60 * 1000L

    fun asked(
        context: Context,
        device: String,
        name: String,
    ) {
        val from = name.ifEmpty { context.getString(R.string.device_without_name) }
        val intent = PhotoActivity.intent(context, device)
        val take = PendingIntent.getActivity(context, 0, intent, PendingIntent.FLAG_IMMUTABLE)
        val notification =
            Notifications
                .builder(context, Notifications.PHOTOS)
                .setContentTitle(context.getString(R.string.photo_asked, from))
                .setPriority(NotificationCompat.PRIORITY_HIGH)
                .setContentIntent(take)
                .setTimeoutAfter(WAITED)
                .addAction(NotificationCompat.Action(0, context.getString(R.string.take_photo), take))
        Notifications.show(context, PHOTO_ID, notification, tag = device)
    }

    /** Until then, the notification stays: the person may first have to allow the camera. */
    fun answered(
        context: Context,
        device: String,
    ) = Notifications.hide(context, PHOTO_ID, device)

    /** Where the camera app writes the next photo. One is taken at a time: what was left before is erased. */
    fun next(context: Context): File {
        forget(context)
        val directory = directory(context).apply { mkdirs() }
        val now = DateTimeFormatter.ofPattern("yyyy-MM-dd HH.mm.ss").format(LocalDateTime.now())
        return File(directory, "Photo $now.jpg")
    }

    /** They are not encrypted: none of them stays. */
    fun forget(context: Context) {
        directory(context).deleteRecursively()
    }

    /** When the app starts. Android can stop it while the camera is open: a recent photo may still be sent. */
    fun forgetOld(context: Context) = directory(context).eraseOldFiles()

    private fun directory(context: Context) = File(context.cacheDir, "photos")

    /** Opens the camera app, which may only write in this file. */
    fun camera(
        context: Context,
        photo: File,
    ): Intent {
        val address = FileProvider.getUriForFile(context, "${context.packageName}.files", photo)
        val intent = Intent(MediaStore.ACTION_IMAGE_CAPTURE).putExtra(MediaStore.EXTRA_OUTPUT, address)
        intent.clipData = ClipData.newRawUri(null, address)
        return intent.addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_READ_URI_PERMISSION)
    }

    /** What the camera app gave back. Some say that they took a photo, and write nothing: [length] is then 0. */
    internal fun shot(
        isAccepted: Boolean,
        length: Long,
    ): Shot =
        when {
            !isAccepted -> Shot.GIVEN_UP
            length == 0L -> Shot.EMPTY
            else -> Shot.TAKEN
        }

    internal fun dataOf(device: String) = "navette:$device".toUri()

    internal fun deviceIn(intent: Intent) = intent.data?.schemeSpecificPart
}
