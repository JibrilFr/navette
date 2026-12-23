package io.github.jibrilfr.navette.platform

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.SystemClock
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.StringRes
import io.github.jibrilfr.navette.NavetteApp
import io.github.jibrilfr.navette.R
import java.io.File

/**
 * Opens the camera of the phone for a computer that asked for a photo, then sends it there. Nothing of its own is
 * drawn. Android can stop this app while the camera is open: the photo is found again afterwards.
 */
class PhotoActivity : ComponentActivity() {
    private val answers by lazy { Answers(this) }
    private var photo: File? = null
    private var askedAt = 0L
    private val camera = registerForActivityResult(Camera(), ::taken)
    private val question = registerForActivityResult(ActivityResultContracts.RequestPermission()) { answered() }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        photo = savedInstanceState?.getString(PHOTO)?.let(::File)
        if (savedInstanceState != null) return
        when (answers.access(Right.CAMERA)) {
            Access.GRANTED -> {
                take()
            }

            Access.CAN_ASK -> {
                askedAt = SystemClock.elapsedRealtime()
                question.launch(Manifest.permission.CAMERA)
            }

            Access.BLOCKED -> {
                openSettings()
            }
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString(PHOTO, photo?.path)
    }

    private fun answered() {
        val isInstant = SystemClock.elapsedRealtime() - askedAt < Answers.INSTANT
        answers.answered(Right.CAMERA, isInstant)
        when {
            Right.CAMERA.isGranted(this) -> take()
            isInstant -> openSettings()
            else -> end(R.string.photo_no_right)
        }
    }

    /** Android does not ask anymore. */
    private fun openSettings() {
        Right.CAMERA.openSettings(this)
        end(R.string.photo_no_right)
    }

    private fun take() {
        Photos.deviceIn(intent)?.let { Photos.answered(this, it) }
        val next = Photos.next(this)
        photo = next
        try {
            camera.launch(Photos.addressOf(this, next))
        } catch (_: ActivityNotFoundException) {
            end(R.string.photo_no_app)
        }
    }

    private fun taken(isTaken: Boolean) {
        // Some camera apps say that they took a photo, and write nothing.
        val photo = photo?.takeIf { isTaken && it.length() > 0 }
        val device = Photos.deviceIn(intent)
        if (photo != null && device != null) {
            (application as NavetteApp).session.outbox.sendPhoto(photo, device)
        } else {
            this.photo?.delete()
        }
        finish()
    }

    private fun end(
        @StringRes text: Int,
    ) {
        Toast.makeText(applicationContext, text, Toast.LENGTH_LONG).show()
        finish()
    }

    /** The camera app may only write in this file. */
    private class Camera : ActivityResultContracts.TakePicture() {
        override fun createIntent(
            context: Context,
            input: Uri,
        ): Intent {
            val intent = super.createIntent(context, input)
            intent.clipData = ClipData.newRawUri(null, input)
            return intent.addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
    }

    companion object {
        private const val PHOTO = "photo"

        fun intent(
            context: Context,
            device: String,
        ): Intent =
            Intent(context, PhotoActivity::class.java)
                .setData(Photos.dataOf(device))
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    }
}
