package io.github.jibrilfr.navette.ui

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import io.github.jibrilfr.navette.R
import kotlinx.coroutines.delay

/** A screen with a title and a way back. */
@Composable
fun Page(
    title: String,
    onBack: (() -> Unit)?,
    modifier: Modifier = Modifier,
    heading: @Composable () -> Unit = { PageTitle(title) },
    content: @Composable ColumnScope.() -> Unit,
) {
    Surface(modifier.fillMaxSize(), color = LocalPalette.current.background) {
        Box(Modifier.fillMaxSize().safeDrawingPadding().imePadding(), Alignment.TopCenter) {
            Column(
                Modifier
                    .widthIn(max = 560.dp)
                    .fillMaxSize()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 20.dp, vertical = 8.dp),
                Arrangement.spacedBy(16.dp),
            ) {
                if (onBack != null) {
                    IconButton(onBack, Modifier.size(48.dp)) {
                        Icon(painterResource(R.drawable.ic_back), stringResource(R.string.back))
                    }
                } else {
                    Spacer(Modifier.size(24.dp))
                }
                heading()
                content()
                Spacer(Modifier.size(16.dp))
            }
        }
    }
}

@Composable
fun PageTitle(
    text: String,
    modifier: Modifier = Modifier,
) = Text(text, modifier.semantics { heading() }, style = MaterialTheme.typography.headlineSmall)

/** [isPage] when it opens a page in the browser. */
@Composable
fun MainButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    @DrawableRes icon: Int? = null,
    isMain: Boolean = true,
    isEnabled: Boolean = true,
    isBusy: Boolean = false,
    isPage: Boolean = false,
) {
    val palette = LocalPalette.current
    val colors =
        if (isMain) {
            ButtonDefaults.buttonColors(palette.action, palette.onAction)
        } else {
            ButtonDefaults.buttonColors(palette.hollow, palette.ink)
        }
    // Most things end before anyone could read that they started.
    var isSlow by remember { mutableStateOf(false) }
    LaunchedEffect(isBusy) {
        if (isBusy) delay(PATIENCE)
        isSlow = isBusy
    }
    Button(
        { if (!isBusy) onClick() },
        modifier.fillMaxWidth().heightIn(min = 56.dp),
        enabled = isEnabled,
        shape = RoundedCornerShape(18.dp),
        colors = colors,
    ) {
        if (isSlow) {
            CircularProgressIndicator(Modifier.size(20.dp), LocalContentColor.current, strokeWidth = 2.dp)
            Spacer(Modifier.width(10.dp))
        } else if (icon != null) {
            Icon(painterResource(icon), null, Modifier.size(22.dp))
            Spacer(Modifier.width(10.dp))
        }
        Text(text, Modifier.weight(1f, fill = false), style = MaterialTheme.typography.labelLarge)
        if (isPage) PageIcon()
    }
}

/** Says that a button leaves the app, for the browser. */
@Composable
internal fun PageIcon() =
    Icon(
        painterResource(R.drawable.ic_page),
        stringResource(R.string.opens_browser),
        Modifier.padding(start = 10.dp).size(18.dp),
    )

/** A rounded frame that groups rows. */
@Composable
fun Frame(
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit,
) {
    val palette = LocalPalette.current
    Surface(
        modifier.fillMaxWidth(),
        shape = RoundedCornerShape(24.dp),
        color = palette.surface,
        contentColor = palette.ink,
        border = BorderStroke(1.dp, palette.line),
    ) {
        Column(content = content)
    }
}

@Composable
fun IconTile(
    @DrawableRes icon: Int,
    modifier: Modifier = Modifier,
) {
    val palette = LocalPalette.current
    Box(modifier.size(46.dp).background(palette.hollow, RoundedCornerShape(15.dp)), Alignment.Center) {
        Icon(painterResource(icon), null, tint = palette.ink)
    }
}

@Composable
fun Explanation(
    @StringRes text: Int,
    modifier: Modifier = Modifier,
) {
    Text(
        stringResource(text),
        modifier,
        color = LocalPalette.current.soft,
        style = MaterialTheme.typography.bodyMedium,
    )
}

/** A row that opens something. */
@Composable
fun LinkRow(
    text: String,
    @DrawableRes icon: Int,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    iconModifier: Modifier = Modifier,
    detail: String? = null,
) {
    val palette = LocalPalette.current
    Surface(onClick, modifier.fillMaxWidth(), color = androidx.compose.ui.graphics.Color.Transparent) {
        Row(
            Modifier.heightIn(min = 60.dp).padding(horizontal = 16.dp, vertical = 8.dp),
            Arrangement.spacedBy(14.dp),
            Alignment.CenterVertically,
        ) {
            Box(Modifier.width(46.dp), Alignment.Center) {
                Icon(painterResource(icon), null, iconModifier, palette.ink)
            }
            Column(Modifier.weight(1f)) {
                Text(text, color = palette.ink, style = MaterialTheme.typography.titleSmall)
                if (detail != null) Text(detail, color = palette.soft, style = MaterialTheme.typography.bodySmall)
            }
            Icon(painterResource(R.drawable.ic_next), null, Modifier.size(20.dp), palette.soft)
        }
    }
}

private const val PATIENCE = 300L
