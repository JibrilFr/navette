package io.github.jibrilfr.navette.ui

import android.widget.Toast
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.lifecycle.awaitInstance
import androidx.camera.view.PreviewView
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.zxing.BinaryBitmap
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import io.github.jibrilfr.navette.R
import java.util.concurrent.Executors

/** Reads a QR code with the camera. Images are only looked at on this phone, and never kept. */
@Composable
fun Scanner(
    onRead: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val view = remember { PreviewView(context) }
    val executor = remember { Executors.newSingleThreadExecutor() }
    val read by rememberUpdatedState(onRead)
    DisposableEffect(Unit) { onDispose { executor.shutdown() } }
    LaunchedEffect(owner) {
        val provider = ProcessCameraProvider.awaitInstance(context)
        val preview = Preview.Builder().build().apply { surfaceProvider = view.surfaceProvider }
        val size = ResolutionStrategy(android.util.Size(1280, 960), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER)
        val analysis =
            ImageAnalysis
                .Builder()
                .setResolutionSelector(ResolutionSelector.Builder().setResolutionStrategy(size).build())
                .build()
        var isFound = false
        analysis.setAnalyzer(executor) { image ->
            val text = image.use(::readQrCode)
            if (text != null) {
                view.post {
                    if (!isFound) {
                        isFound = true
                        read(text)
                    }
                }
            }
        }
        try {
            provider.unbindAll()
            provider.bindToLifecycle(owner, CameraSelector.DEFAULT_BACK_CAMERA, preview, analysis)
            kotlinx.coroutines.awaitCancellation()
        } catch (_: IllegalArgumentException) {
            Toast.makeText(context, R.string.no_camera, Toast.LENGTH_LONG).show()
        } finally {
            provider.unbindAll()
        }
    }
    AndroidView({ view }, modifier)
}

private fun readQrCode(image: ImageProxy): String? {
    // The first plane is the brightness.
    val plane = image.planes[0]
    val bytes = ByteArray(plane.buffer.remaining()).also(plane.buffer::get)
    val height = minOf(image.height, bytes.size / plane.rowStride)
    val width = minOf(image.width, plane.rowStride)
    val source = PlanarYUVLuminanceSource(bytes, plane.rowStride, height, 0, 0, width, height, false)
    return try {
        QRCodeReader().decode(BinaryBitmap(HybridBinarizer(source))).text
    } catch (_: ReaderException) {
        null
    }
}
