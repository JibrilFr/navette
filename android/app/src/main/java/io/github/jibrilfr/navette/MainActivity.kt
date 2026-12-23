package io.github.jibrilfr.navette

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import io.github.jibrilfr.navette.ui.NavetteRoot
import io.github.jibrilfr.navette.ui.NavetteTheme
import io.github.jibrilfr.navette.ui.setUsesSystemColors
import io.github.jibrilfr.navette.ui.usesSystemColors

/** Every screen of the app, drawn with Compose. */
class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val session = (application as NavetteApp).session
        if (savedInstanceState == null) read(intent)
        setContent {
            var isSystem by remember { mutableStateOf(usesSystemColors(this)) }
            NavetteTheme(isSystem) {
                NavetteRoot(session, isSystem, {
                    isSystem = it
                    setUsesSystemColors(this, it)
                })
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        read(intent)
    }

    /** A QR code of Navette is a link: the camera of the phone opens it here. */
    private fun read(intent: Intent) {
        if (intent.action == Intent.ACTION_VIEW) (application as NavetteApp).session.scanned.value = intent.dataString
    }
}
