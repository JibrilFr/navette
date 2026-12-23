package io.github.jibrilfr.navette.ui

import android.os.Build
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.credentials.CreatePasswordRequest
import androidx.credentials.CredentialManager
import androidx.credentials.exceptions.CreateCredentialCancellationException
import androidx.credentials.exceptions.CreateCredentialException
import io.github.jibrilfr.navette.R
import kotlinx.coroutines.launch

/** Shows the recovery words, once. */
@Composable
fun WordsScreen(
    relay: String,
    words: String,
    onDone: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var isKept by rememberSaveable { mutableStateOf(false) }
    Page(stringResource(R.string.words_title), null, modifier) {
        SecretWindow()
        Explanation(R.string.words_text)
        Frame {
            Column(Modifier.padding(20.dp), Arrangement.spacedBy(10.dp)) {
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
        Text(stringResource(R.string.words_relay, relay.trim()), style = MaterialTheme.typography.bodySmall)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) SaveButton(relay.trim(), words)
        CopyButton(stringResource(R.string.words_to_copy, relay.trim(), words), isSecret = true)
        Row(Modifier.heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
            Checkbox(isKept, { isKept = it })
            Text(stringResource(R.string.words_kept), style = MaterialTheme.typography.bodyMedium)
        }
        MainButton(stringResource(R.string.next), onDone, isEnabled = isKept)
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
