package io.github.jibrilfr.navette.ui

import android.net.Uri
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.credentials.CreatePasswordRequest
import androidx.credentials.CredentialManager
import androidx.credentials.exceptions.CreateCredentialCancellationException
import androidx.credentials.exceptions.CreateCredentialException
import io.github.jibrilfr.navette.Creation
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.ExchangeContent
import io.github.jibrilfr.navette.platform.Clipboard
import io.github.jibrilfr.navette.platform.RecoverySheet
import kotlinx.coroutines.launch

/** Shows the recovery words, once. */
@Composable
fun WordsScreen(
    creation: Creation.Words,
    onDone: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val (relay, words) = creation
    var isKept by rememberSaveable { mutableStateOf(false) }
    var result by rememberSaveable { mutableStateOf<Int?>(null) }
    Page(stringResource(R.string.words_title), null, modifier) {
        SecretWindow()
        Explanation(R.string.words_text)
        Frame {
            WordsActions(RecoverySheet(LocalContext.current, relay.trim(), words), { result = it })
            Column(Modifier.padding(20.dp, 0.dp, 20.dp, 20.dp), Arrangement.spacedBy(10.dp)) {
                words.split(' ').chunked(2).forEachIndexed { row, pair ->
                    Row(Modifier.fillMaxWidth()) {
                        pair.forEachIndexed { column, word ->
                            Text(
                                stringResource(R.string.numbered, row * 2 + column + 1, word),
                                Modifier.weight(1f),
                                style = MaterialTheme.typography.titleSmall,
                            )
                        }
                    }
                }
            }
        }
        result?.let { Notice(stringResource(it), isProblem = it == R.string.sheet_not_saved) }
        Text(stringResource(R.string.words_relay, relay.trim()), style = MaterialTheme.typography.bodySmall)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) SaveButton(relay.trim(), words)
        if (creation.isKeyLeft) DeleteKeyNotice()
        CheckRow(stringResource(R.string.words_kept), isKept, { isKept = it })
        MainButton(stringResource(R.string.next), onDone, isEnabled = isKept)
    }
}

/** Copies the words, prints them or saves them. */
@Composable
private fun WordsActions(
    sheet: RecoverySheet,
    onResult: (Int) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var isOpen by remember { mutableStateOf(false) }
    var isCopied by remember { mutableStateOf(false) }
    val name = stringResource(R.string.sheet_name)
    val save = { uri: Uri?, content: () -> ByteArray ->
        if (uri != null) {
            scope.launch {
                onResult(if (sheet.save(uri, content())) R.string.sheet_saved else R.string.sheet_not_saved)
            }
        }
    }
    val pdf =
        rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/pdf")) {
            save(it, sheet::pdf)
        }
    val text =
        rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/plain")) {
            save(it, sheet.text::encodeToByteArray)
        }
    Row(Modifier.fillMaxWidth().padding(8.dp, 6.dp), Arrangement.End) {
        SmallButton(if (isCopied) R.string.copied else R.string.copy, R.drawable.ic_copy) {
            scope.launch {
                val note = ExchangeContent.Text(sheet.text)
                isCopied = Clipboard.put(context, note, isOneTime = false, isSensitive = true)
            }
        }
        Box {
            SmallButton(R.string.download, R.drawable.ic_download) { isOpen = true }
            DropdownMenu(isOpen, { isOpen = false }, containerColor = LocalPalette.current.surface) {
                val choices =
                    listOf(
                        R.string.print to sheet::print,
                        R.string.save_pdf to { pdf.launch("$name.pdf") },
                        R.string.save_text to { text.launch("$name.txt") },
                    )
                choices.forEach { (label, action) ->
                    DropdownMenuItem({ Text(stringResource(label)) }, {
                        isOpen = false
                        action()
                    })
                }
            }
        }
    }
}

@Composable
private fun SmallButton(
    @StringRes text: Int,
    @DrawableRes icon: Int,
    onClick: () -> Unit,
) {
    val ink = LocalPalette.current.ink
    TextButton(onClick) {
        Icon(painterResource(icon), null, Modifier.padding(end = 6.dp).size(18.dp), ink)
        Text(stringResource(text), color = ink)
    }
}

/** Offers the words to the password manager that the person chose in Android. */
@Composable
private fun SaveButton(
    relay: String,
    words: String,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var result by remember { mutableStateOf<Int?>(null) }
    MainButton(
        stringResource(result ?: R.string.save_password),
        {
            scope.launch {
                result =
                    try {
                        val request = CreatePasswordRequest(relay, words)
                        CredentialManager.create(context).createCredential(context, request)
                        R.string.saved
                    } catch (_: CreateCredentialCancellationException) {
                        null
                    } catch (_: CreateCredentialException) {
                        R.string.no_password_manager
                    }
            }
        },
        isMain = false,
    )
}
