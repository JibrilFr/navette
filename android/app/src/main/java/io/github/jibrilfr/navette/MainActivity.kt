package io.github.jibrilfr.navette

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import io.github.jibrilfr.navette.ui.HomeScreen
import io.github.jibrilfr.navette.ui.NavetteTheme

/** The only activity of the app. Every screen is drawn with Compose. */
class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            NavetteTheme {
                HomeScreen()
            }
        }
    }
}
