package io.github.jibrilfr.navette.platform

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.widget.Toast
import io.github.jibrilfr.navette.NavetteApp
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.Failure
import io.github.jibrilfr.navette.outcome
import io.github.jibrilfr.navette.ui.Sentence
import io.github.jibrilfr.navette.ui.clipboardMessage
import io.github.jibrilfr.navette.ui.read
import io.github.jibrilfr.navette.ui.sentence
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
            val text = if (copied == null) app.getString(R.string.clipboard_empty) else send(app, copied)
            Toast.makeText(app, text, Toast.LENGTH_SHORT).show()
        }
    }

    /** Returns what to say of it. */
    private suspend fun send(
        app: NavetteApp,
        copied: Copied,
    ): String =
        try {
            val exchange = app.session.ask { it.sendClipboard(copied.content, copied.isSensitive, false) }
            app.resources.read(app.session.outcome(listOf(exchange)).sentence() ?: Sentence.Plain(R.string.sending))
        } catch (failure: Failure) {
            app.getString(failure.clipboardMessage())
        }

    companion object {
        fun intent(context: Context): Intent =
            Intent(context, SendActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_MULTIPLE_TASK)
    }
}
