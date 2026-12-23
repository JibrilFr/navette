package io.github.jibrilfr.navette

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
}
