package io.github.jibrilfr.navette.ui

import android.app.Activity
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.platform.LocalView
import androidx.core.view.WindowCompat

/** The sky is dark in both themes: the time and the icons of Android must be light over it. */
@Composable
internal fun StatusBar(isUnderSky: Boolean) {
    val view = LocalView.current
    val isLight = !isSystemInDarkTheme() && !isUnderSky
    SideEffect {
        val window = (view.context as? Activity)?.window
        if (window != null) WindowCompat.getInsetsController(window, view).isAppearanceLightStatusBars = isLight
    }
}
