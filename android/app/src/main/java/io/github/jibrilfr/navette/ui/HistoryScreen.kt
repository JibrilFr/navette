package io.github.jibrilfr.navette.ui

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.os.Build
import android.widget.Toast
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.Session
import io.github.jibrilfr.navette.core.Delivery
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.Exchange
import io.github.jibrilfr.navette.core.ExchangeKind
import io.github.jibrilfr.navette.platform.Clipboard
import io.github.jibrilfr.navette.platform.PastedImages

/** What was sent and received lately. */
@Composable
fun HistoryScreen(
    session: Session,
    exchanges: List<Exchange>,
    devices: List<Device>,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val action = rememberAction()
    var isClearing by remember { mutableStateOf(false) }
    Page(stringResource(R.string.recent_exchanges), onBack, modifier) {
        if (exchanges.isEmpty()) {
            Explanation(R.string.history_empty)
            return@Page
        }
        Explanation(R.string.history_text)
        FailureNotice(action.failure)
        Frame {
            exchanges.forEachIndexed { at, exchange ->
                if (at > 0) HorizontalDivider(color = LocalPalette.current.line)
                ExchangeRow(
                    exchange,
                    devices,
                    { action.run { use(context, session, exchange) } },
                    { action.run { session.ask { it.forgetExchanges(exchange.id) } } },
                    { action.run { session.ask { it.resend(exchange.id) } } },
                )
            }
        }
        MainButton(stringResource(R.string.clear_history), { isClearing = true }, isMain = false)
    }
    if (isClearing) {
        Confirmation(
            stringResource(R.string.clear_history_title),
            stringResource(R.string.clear_history_text),
            stringResource(R.string.clear_history),
            { isClearing = false },
            {
                action.run {
                    session.ask { it.forgetExchanges(null) }
                    PastedImages.forget(context)
                }
            },
        )
    }
}

/** Copies a text or an image again, and opens a file. */
private suspend fun use(
    context: Context,
    session: Session,
    exchange: Exchange,
) {
    val kind = exchange.kind
    if (kind !is ExchangeKind.File) {
        val content = session.ask { it.exchangeContent(exchange.id) }
        val isSecret = kind is ExchangeKind.Text && kind.preview.isEmpty()
        val isCopied = Clipboard.put(context, content, isOneTime = false, isSensitive = isSecret)
        // Android shows itself what was copied since version 13.
        val isShown = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
        val text = if (isCopied) R.string.copied.takeUnless { isShown } else R.string.copy_failed
        if (text != null) Toast.makeText(context, text, Toast.LENGTH_SHORT).show()
    } else if (kind.location.isNotEmpty()) {
        val uri = kind.location.toUri()
        val view =
            Intent(Intent.ACTION_VIEW)
                .setDataAndType(uri, context.contentResolver.getType(uri))
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        try {
            context.startActivity(view)
        } catch (_: ActivityNotFoundException) {
            Toast.makeText(context, R.string.cannot_open, Toast.LENGTH_SHORT).show()
        } catch (_: SecurityException) {
            // What Android answers when the file was deleted.
            Toast.makeText(context, R.string.failure_not_found, Toast.LENGTH_SHORT).show()
        }
    }
}

@Composable
private fun ExchangeRow(
    exchange: Exchange,
    devices: List<Device>,
    onClick: () -> Unit,
    onForget: () -> Unit,
    onResend: () -> Unit,
) {
    val palette = LocalPalette.current
    val kind = exchange.kind
    val (icon, title) = look(kind)
    // A file that was sent stayed where it was: there is nothing to open.
    val isUsable = kind !is ExchangeKind.File || kind.location.isNotEmpty()
    Surface(onClick, Modifier.fillMaxWidth(), enabled = isUsable, color = Color.Transparent) {
        Row(
            Modifier.heightIn(min = 72.dp).padding(start = 16.dp, top = 10.dp, end = 4.dp, bottom = 10.dp),
            Arrangement.spacedBy(14.dp),
            Alignment.CenterVertically,
        ) {
            IconTile(icon)
            Column(Modifier.weight(1f)) {
                Text(
                    title,
                    color = palette.ink,
                    overflow = TextOverflow.Ellipsis,
                    maxLines = 2,
                    style = MaterialTheme.typography.titleSmall,
                )
                Text(way(exchange), color = palette.soft, style = MaterialTheme.typography.bodySmall)
                Text(
                    moment(LocalContext.current, exchange.time),
                    color = palette.soft,
                    style = MaterialTheme.typography.bodySmall,
                )
                if (exchange.isSent) SentState(exchange.delivery)
                SendAgain(again(exchange, devices), onResend)
            }
            IconButton(onForget, Modifier.size(48.dp)) {
                val forget = stringResource(R.string.forget_this, title)
                Icon(painterResource(R.drawable.ic_close), forget, tint = palette.soft)
            }
        }
    }
}

@Composable
private fun look(kind: ExchangeKind): Pair<Int, String> =
    when (kind) {
        is ExchangeKind.Text -> R.drawable.ic_copy to kind.preview.ifEmpty { stringResource(R.string.secret_text) }
        ExchangeKind.Image -> R.drawable.ic_image to stringResource(R.string.image)
        is ExchangeKind.File -> R.drawable.ic_file to kind.name
    }

/** Where it comes from, or where it goes. */
@Composable
private fun way(exchange: Exchange): String =
    when {
        !exchange.isSent -> {
            stringResource(
                R.string.received_from,
                exchange.device.ifEmpty { stringResource(R.string.device_without_name) },
            )
        }

        exchange.device.isEmpty() -> {
            stringResource(R.string.sent_to_all)
        }

        else -> {
            stringResource(R.string.sent_to, exchange.device)
        }
    }

/** How far something that was sent went. */
@Composable
private fun SentState(delivery: Delivery) {
    val palette = LocalPalette.current
    val state = delivery.read() ?: return
    val isLost = delivery is Delivery.Missed || delivery is Delivery.Refused
    val color =
        when {
            isLost -> palette.problem
            delivery == Delivery.Arrived -> palette.connected
            else -> palette.ink
        }
    Text(state, color = color, style = MaterialTheme.typography.bodySmall)
}

@Composable
private fun SendAgain(
    again: Again,
    onResend: () -> Unit,
) {
    val palette = LocalPalette.current
    if (again == Again.RESEND) {
        TextButton(onResend, Modifier.heightIn(min = 48.dp), contentPadding = PaddingValues(end = 12.dp)) {
            Text(stringResource(R.string.send_again), color = palette.ink, style = MaterialTheme.typography.labelLarge)
        }
    } else if (again == Again.CHOOSE) {
        Text(stringResource(R.string.choose_again), color = palette.soft, style = MaterialTheme.typography.bodySmall)
    }
}
