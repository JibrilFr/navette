package io.github.jibrilfr.navette.ui

import android.content.Context
import android.content.pm.PackageManager
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.platform.Right
import kotlinx.coroutines.launch

/** How much of the ink makes the grey of the square. */
private const val GREY = .09f

/** What the camera sees or, as long as Android does not allow it, the same square with a way to allow it. */
@Composable
internal fun CameraSquare(
    rights: Rights,
    onRead: (String) -> Unit,
    modifier: Modifier = Modifier,
) = Box(modifier.fillMaxWidth(), Alignment.Center) {
    val scope = rememberCoroutineScope()
    val square =
        Modifier
            .widthIn(max = 400.dp)
            .fillMaxWidth()
            .aspectRatio(1f)
            .clip(RoundedCornerShape(24.dp))
            .background(LocalPalette.current.ink.copy(alpha = GREY))
    if (rights.isGranted(Right.CAMERA)) {
        val description = stringResource(R.string.camera_view)
        Box(square.semantics { contentDescription = description }) { Scanner(onRead, Modifier.fillMaxSize()) }
    } else {
        // Android is never asked before the person touches it.
        Closed(square.clickable(role = Role.Button) { scope.launch { rights.allow(Right.CAMERA) } })
    }
}

@Composable
private fun Closed(modifier: Modifier = Modifier) =
    Box(modifier) {
        val color = LocalPalette.current.soft
        Column(
            Modifier.fillMaxSize().padding(24.dp),
            Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
            Alignment.CenterHorizontally,
        ) {
            Icon(painterResource(R.drawable.ic_scan), null, Modifier.size(56.dp), color)
            Text(
                stringResource(R.string.camera_allow),
                color = color,
                textAlign = TextAlign.Center,
                style = MaterialTheme.typography.bodyMedium,
            )
        }
    }

internal fun hasCamera(context: Context) = context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)
