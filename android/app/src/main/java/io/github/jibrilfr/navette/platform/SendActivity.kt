package io.github.jibrilfr.navette.platform

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.widget.Toast
import io.github.jibrilfr.navette.NavetteApp
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.Failure
import io.github.jibrilfr.navette.ui.message
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch

/** Sends the clipboard, then closes. Nothing is drawn: Android only lets the app that has the focus read it. */
class SendActivity : Activity() {
    private var isDone = false

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (!hasFocus || isDone) return
        isDone = true
        val app = application as NavetteApp
        app.session.scope.launch(Dispatchers.Main) {
            val copied = Clipboard.read(this@SendActivity)
            finish()
            val text =
                if (copied == null) {
                    R.string.clipboard_empty
                } else {
                    try {
                        app.session.ask { it.sendClipboard(copied.content, copied.isSensitive, false) }
                        R.string.sent
                    } catch (failure: Failure) {
                        failure.message()
                    }
                }
            Toast.makeText(app, text, Toast.LENGTH_SHORT).show()
        }
    }

    companion object {
        fun intent(context: Context): Intent =
            Intent(context, SendActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_MULTIPLE_TASK)
    }
}
