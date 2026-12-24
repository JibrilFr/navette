package io.github.jibrilfr.navette.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.windowInsetsTopHeight
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import io.github.jibrilfr.navette.R

/** A screen under the sky of Navette: the first one, and the home screen. */
@Composable
fun SkyPage(
    title: String,
    modifier: Modifier = Modifier,
    flame: Flame = Flame.FULL,
    shuttle: Shuttle? = null,
    buttons: @Composable RowScope.() -> Unit = {},
    banner: @Composable () -> Unit = {},
    content: @Composable ColumnScope.() -> Unit,
) {
    val palette = LocalPalette.current
    val scroll = rememberScrollState()
    Box(modifier.fillMaxSize().background(palette.background)) {
        Column(Modifier.fillMaxSize().verticalScroll(scroll), horizontalAlignment = Alignment.CenterHorizontally) {
            Header(title, flame, shuttle, banner, buttons)
            Column(
                Modifier
                    .offset(y = (-26).dp)
                    .fillMaxWidth()
                    .background(palette.background, RoundedCornerShape(topStart = 28.dp, topEnd = 28.dp))
                    .padding(start = 16.dp, top = 22.dp, end = 16.dp)
                    .windowInsetsPadding(WindowInsets.navigationBars),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Column(Modifier.widthIn(max = 560.dp), Arrangement.spacedBy(16.dp), content = content)
            }
        }
        // The time and the icons of Android are light: what scrolls must not pass behind them.
        Spacer(
            Modifier
                .fillMaxWidth()
                .windowInsetsTopHeight(WindowInsets.statusBars)
                .graphicsLayer { alpha = (scroll.value / size.height).coerceIn(0f, 1f) }
                .background(palette.sky.last()),
        )
    }
}

@Composable
private fun Header(
    title: String,
    flame: Flame,
    shuttle: Shuttle?,
    banner: @Composable () -> Unit,
    content: @Composable RowScope.() -> Unit,
) {
    Box(Modifier.fillMaxWidth().heightIn(min = 268.dp)) {
        Sky(flame, shuttle, Modifier.matchParentSize())
        Column(Modifier.statusBarsPadding()) {
            Box(Modifier.fillMaxWidth().padding(horizontal = 16.dp), Alignment.Center) { banner() }
            Column(Modifier.padding(start = 24.dp, end = 8.dp, bottom = 46.dp)) {
                Row(
                    Modifier.fillMaxWidth().heightIn(min = 48.dp),
                    Arrangement.SpaceBetween,
                    Alignment.CenterVertically,
                ) {
                    Text(
                        stringResource(R.string.app_name),
                        color = Color.White,
                        style = MaterialTheme.typography.titleLarge,
                    )
                    content()
                }
                Spacer(Modifier.heightIn(min = 70.dp))
                Text(
                    title,
                    Modifier.widthIn(max = 230.dp).semantics { heading() },
                    Color.White,
                    style = MaterialTheme.typography.headlineLarge,
                )
            }
        }
    }
}
