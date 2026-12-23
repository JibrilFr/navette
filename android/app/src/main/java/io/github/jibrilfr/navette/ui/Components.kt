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
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.Failure

/** A screen with a title and a way back. */
@Composable
fun Page(
    title: String,
    onBack: (() -> Unit)?,
    modifier: Modifier = Modifier,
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
                Text(title, Modifier.semantics { heading() }, style = MaterialTheme.typography.headlineSmall)
                content()
                Spacer(Modifier.size(16.dp))
            }
        }
    }
}

@Composable
fun MainButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    @DrawableRes icon: Int? = null,
    isMain: Boolean = true,
    isEnabled: Boolean = true,
    isBusy: Boolean = false,
) {
    val palette = LocalPalette.current
    val colors =
        if (isMain) {
            ButtonDefaults.buttonColors(palette.action, palette.onAction)
        } else {
            ButtonDefaults.buttonColors(palette.hollow, palette.ink)
        }
    Button(
        onClick,
        modifier.fillMaxWidth().heightIn(min = 56.dp),
        enabled = isEnabled && !isBusy,
        shape = RoundedCornerShape(18.dp),
        colors = colors,
    ) {
        if (isBusy) {
            CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
            Spacer(Modifier.width(10.dp))
        } else if (icon != null) {
            Icon(painterResource(icon), null, Modifier.size(22.dp))
            Spacer(Modifier.width(10.dp))
        }
        Text(text, style = MaterialTheme.typography.labelLarge)
    }
}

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

/** Says something important, next to what it is about. */
@Composable
fun Notice(
    text: String,
    modifier: Modifier = Modifier,
    isProblem: Boolean = true,
    onClick: (() -> Unit)? = null,
) {
    val palette = LocalPalette.current
    val color = if (isProblem) palette.problem else palette.ink
    val shape = RoundedCornerShape(18.dp)
    val content = @Composable {
        Text(text, Modifier.padding(16.dp, 14.dp), color = color, style = MaterialTheme.typography.bodyMedium)
    }
    val full = modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite }
    if (onClick == null) {
        Surface(full, shape, palette.hollow, content = content)
    } else {
        Surface(onClick, full, shape = shape, color = palette.hollow, content = content)
    }
}

@Composable
fun FailureNotice(
    failure: Failure?,
    modifier: Modifier = Modifier,
) {
    if (failure != null) Notice(stringResource(failure.message()), modifier)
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
    detail: String? = null,
) {
    val palette = LocalPalette.current
    Surface(onClick, modifier.fillMaxWidth(), color = androidx.compose.ui.graphics.Color.Transparent) {
        Row(
            Modifier.heightIn(min = 60.dp).padding(horizontal = 16.dp, vertical = 8.dp),
            Arrangement.spacedBy(14.dp),
            Alignment.CenterVertically,
        ) {
            Box(Modifier.width(46.dp), Alignment.Center) { Icon(painterResource(icon), null, tint = palette.ink) }
            Column(Modifier.weight(1f)) {
                Text(text, color = palette.ink, style = MaterialTheme.typography.titleSmall)
                if (detail != null) Text(detail, color = palette.soft, style = MaterialTheme.typography.bodySmall)
            }
            Icon(painterResource(R.drawable.ic_next), null, Modifier.size(20.dp), palette.soft)
        }
    }
}
