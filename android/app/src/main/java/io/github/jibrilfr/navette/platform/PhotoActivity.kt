package io.github.jibrilfr.navette.platform

import android.Manifest
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.os.SystemClock
import android.widget.Toast
import androidx.annotation.StringRes
import io.github.jibrilfr.navette.NavetteApp
import io.github.jibrilfr.navette.R
import java.io.File

/**
 * Opens the camera of the phone for a computer that asked for a photo, then sends it there. Nothing of its own is
 * drawn. Android can stop this app while the camera is open: the photo is found again afterwards.
 */
class PhotoActivity : Activity() {
    private val answers by lazy { Answers(this) }
    private var photo: File? = null
    private var askedAt = 0L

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
                requestPermissions(arrayOf(Manifest.permission.CAMERA), CAMERA)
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

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<String>,
        grantResults: IntArray,
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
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
            startActivityForResult(Photos.camera(this, next), CAMERA)
        } catch (_: ActivityNotFoundException) {
            end(R.string.photo_no_app)
        }
    }

    override fun onActivityResult(
        requestCode: Int,
        resultCode: Int,
        data: Intent?,
    ) {
        super.onActivityResult(requestCode, resultCode, data)
        // Some camera apps say that they took a photo, and write nothing.
        val taken = photo?.takeIf { resultCode == RESULT_OK && it.length() > 0 }
        val device = Photos.deviceIn(intent)
        if (taken != null && device != null) {
            (application as NavetteApp).session.outbox.sendPhoto(taken, device)
        } else {
            photo?.delete()
        }
        finish()
    }

    private fun end(
        @StringRes text: Int,
    ) {
        Toast.makeText(applicationContext, text, Toast.LENGTH_LONG).show()
        finish()
    }

    companion object {
        private const val PHOTO = "photo"
        private const val CAMERA = 1

        fun intent(
            context: Context,
            device: String,
        ): Intent =
            Intent(context, PhotoActivity::class.java)
                .setData(Photos.dataOf(device))
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    }
}
