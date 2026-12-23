package io.github.jibrilfr.navette.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.phone.PhoneApp
import io.github.jibrilfr.navette.phone.PhoneChoicesStore
import io.github.jibrilfr.navette.phone.phoneApps
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** The apps whose notifications appear on the computers. */
@Composable
fun AppsScreen(
    store: PhoneChoicesStore,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val choices by store.choices.collectAsStateWithLifecycle()
    val apps by produceState(emptyList<PhoneApp>()) { value = withContext(Dispatchers.IO) { phoneApps(context) } }
    var search by rememberSaveable { mutableStateOf("") }
    val found = apps.filter { it.name.contains(search.trim(), ignoreCase = true) }
    Surface(modifier.fillMaxSize(), color = LocalPalette.current.background) {
        Box(Modifier.fillMaxSize().safeDrawingPadding().imePadding(), Alignment.TopCenter) {
            LazyColumn(
                Modifier.widthIn(max = 560.dp).fillMaxSize().padding(horizontal = 20.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                item {
                    IconButton(onBack, Modifier.size(48.dp)) {
                        Icon(painterResource(R.drawable.ic_back), stringResource(R.string.back))
                    }
                }
                item { Title() }
                item {
                    Frame {
                        SwitchRow(R.string.new_apps, R.string.new_apps_detail, choices.sharesNewApps, { isOn ->
                            store.change { it.copy(sharesNewApps = isOn) }
                        })
                    }
                }
                item { SearchField(search) { search = it } }
                items(found, PhoneApp::id) { app ->
                    AppRow(app.name, choices.isOn(app.id), { isOn ->
                        store.change { it.copy(apps = it.apps + (app.id to isOn)) }
                    })
                }
            }
        }
    }
}

@Composable
private fun Title() {
    Text(
        stringResource(R.string.choose_apps),
        Modifier.padding(bottom = 8.dp).semantics { heading() },
        style = MaterialTheme.typography.headlineSmall,
    )
}

@Composable
private fun SearchField(
    text: String,
    onText: (String) -> Unit,
) {
    OutlinedTextField(
        text,
        onText,
        Modifier.fillMaxWidth(),
        label = { Text(stringResource(R.string.search_app)) },
        singleLine = true,
        shape = RoundedCornerShape(18.dp),
    )
}

@Composable
private fun AppRow(
    name: String,
    isOn: Boolean,
    onChange: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier
            .toggleable(isOn, role = Role.Switch, onValueChange = onChange)
            .fillMaxWidth()
            .heightIn(min = 56.dp)
            .padding(16.dp, 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(name, Modifier.weight(1f).padding(end = 12.dp), style = MaterialTheme.typography.bodyLarge)
        Switch(isOn, null)
    }
}
