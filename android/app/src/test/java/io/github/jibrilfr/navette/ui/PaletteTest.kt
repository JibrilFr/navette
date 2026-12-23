package io.github.jibrilfr.navette.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import org.junit.Assert.assertTrue
import org.junit.Test

class PaletteTest {
    @Test
    fun `every text can be read on what is behind it`() =
        listOf(dawnLight, dawnDark).forEach { palette ->
            val backgrounds = listOf(palette.background, palette.surface, palette.hollow)
            val texts = listOf(palette.ink, palette.soft, palette.accent, palette.problem)
            for (text in texts) for (background in backgrounds) assertReadable(text, background)
            assertReadable(palette.connected, palette.surface)
            assertReadable(palette.onAction, palette.action)
        }

    /** The contrast that WCAG asks for a text. */
    private fun assertReadable(
        text: Color,
        background: Color,
    ) {
        val (dark, light) = listOf(text.luminance(), background.luminance()).sorted()
        val contrast = (light + LIGHT) / (dark + LIGHT)
        assertTrue("$contrast for $text on $background", contrast >= 4.5f)
    }

    private companion object {
        const val LIGHT = .05f
    }
}
