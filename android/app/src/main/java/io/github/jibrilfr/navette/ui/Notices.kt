package io.github.jibrilfr.navette.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import io.github.jibrilfr.navette.core.Failure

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
    val content = @Composable {
        Text(text, Modifier.padding(16.dp, 14.dp), color = color, style = MaterialTheme.typography.bodyMedium)
    }
    val full = modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite }
    if (onClick == null) {
        Surface(full, noticeShape, palette.hollow, content = content)
    } else {
        Surface(onClick, full, shape = noticeShape, color = palette.hollow, content = content)
    }
}

/** Says something, and what can be done about it. [isPage] when that opens a page in the browser. */
@Composable
fun ActionNotice(
    text: String,
    action: String,
    onAction: () -> Unit,
    modifier: Modifier = Modifier,
    isProblem: Boolean = false,
    other: String? = null,
    onOther: () -> Unit = {},
    isPage: Boolean = false,
) {
    val palette = LocalPalette.current
    Surface(modifier.fillMaxWidth(), noticeShape, palette.hollow) {
        Column(Modifier.padding(start = 16.dp, top = 14.dp, end = 8.dp, bottom = 4.dp)) {
            Text(
                text,
                Modifier.padding(end = 8.dp).semantics { liveRegion = LiveRegionMode.Polite },
                color = if (isProblem) palette.problem else palette.ink,
                style = MaterialTheme.typography.bodyMedium,
            )
            FlowRow(Modifier.fillMaxWidth(), Arrangement.End) {
                if (other != null) NoticeButton(other, onOther, isMain = false)
                NoticeButton(action, onAction, isPage = isPage)
            }
        }
    }
}

@Composable
private fun NoticeButton(
    text: String,
    onClick: () -> Unit,
    isMain: Boolean = true,
    isPage: Boolean = false,
) {
    val palette = LocalPalette.current
    val color = if (isMain) palette.ink else palette.soft
    val colors = ButtonDefaults.textButtonColors(contentColor = color)
    TextButton(onClick, Modifier.heightIn(min = 48.dp), colors = colors) {
        Text(text, style = MaterialTheme.typography.labelLarge)
        if (isPage) PageIcon()
    }
}

@Composable
fun FailureNotice(
    failure: Failure?,
    modifier: Modifier = Modifier,
) {
    if (failure != null) Notice(stringResource(failure.message()), modifier)
}

private val noticeShape = RoundedCornerShape(18.dp)
