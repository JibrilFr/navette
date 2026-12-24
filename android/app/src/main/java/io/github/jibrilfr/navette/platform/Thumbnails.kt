package io.github.jibrilfr.navette.platform

import android.content.Context
import android.graphics.Bitmap
import android.net.Uri
import android.util.Log
import android.util.Size
import androidx.core.app.NotificationCompat

/** The small versions of the received images. */
internal object Thumbnails {
    private const val SIZE = 640

    fun isImage(
        context: Context,
        saved: Uri,
    ) = context.contentResolver.getType(saved)?.startsWith("image/") == true

    fun of(
        context: Context,
        saved: Uri,
    ): Bitmap? {
        if (!isImage(context, saved)) return null
        // Whatever another device calls an image may not be one.
        return runCatching { context.contentResolver.loadThumbnail(saved, Size(SIZE, SIZE), null) }
            .onFailure { Log.w("Navette", "no thumbnail: ${it::class.simpleName}") }
            .getOrNull()
    }

    fun show(
        notification: NotificationCompat.Builder,
        image: Bitmap,
    ) {
        val large = NotificationCompat.BigPictureStyle().bigPicture(image)
        // Once open, the image is shown only once.
        notification.setLargeIcon(image).setStyle(large.bigLargeIcon(null as Bitmap?))
    }
}
