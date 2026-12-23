package io.github.jibrilfr.navette.platform

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.widget.Toast
import androidx.annotation.StringRes
import androidx.core.app.NotificationCompat
import androidx.core.net.toUri
import io.github.jibrilfr.navette.NavetteApp
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.core.Failure
import io.github.jibrilfr.navette.outcome
import io.github.jibrilfr.navette.ui.message
import io.github.jibrilfr.navette.ui.read
import io.github.jibrilfr.navette.ui.sentence
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Does what the buttons of the notifications say, without opening the app. */
class NotificationActions : BroadcastReceiver() {
    override fun onReceive(
        context: Context,
        intent: Intent,
    ) {
        val id = intent.data?.schemeSpecificPart ?: return
        val session = (context.applicationContext as NavetteApp).session
        val pending = goAsync()
        session.scope.launch {
            try {
                when (intent.action) {
                    RESEND -> resend(context.applicationContext, session, id)
                    CANCEL -> session.transfers.cancel(id)
                }
            } finally {
                pending.finish()
            }
        }
    }

    private suspend fun resend(
        context: Context,
        session: Session,
        id: String,
    ) {
        ProblemNotifications.forgetNotDelivered(context, id)
        val text =
            try {
                val exchange = session.ask { it.resend(id) }
                session.outcome(listOf(exchange)).sentence()?.let(context.resources::read)
            } catch (failure: Failure) {
                context.getString(failure.message())
            }
        if (text != null) withContext(Dispatchers.Main) { Toast.makeText(context, text, Toast.LENGTH_LONG).show() }
    }

    companion object {
        private const val RESEND = "io.github.jibrilfr.navette.RESEND"
        private const val CANCEL = "io.github.jibrilfr.navette.CANCEL"

        fun resend(
            context: Context,
            exchange: String,
        ) = action(context, RESEND, exchange, R.string.send_again)

        fun cancel(
            context: Context,
            transfer: String,
        ) = action(context, CANCEL, transfer, R.string.cancel)

        private fun action(
            context: Context,
            name: String,
            id: String,
            @StringRes label: Int,
        ): NotificationCompat.Action {
            // Android tells apart the intents by their data, not by their extras.
            val intent = Intent(context, NotificationActions::class.java).setAction(name).setData("navette:$id".toUri())
            val pending = PendingIntent.getBroadcast(context, 0, intent, PendingIntent.FLAG_IMMUTABLE)
            return NotificationCompat.Action(0, context.getString(label), pending)
        }
    }
}
