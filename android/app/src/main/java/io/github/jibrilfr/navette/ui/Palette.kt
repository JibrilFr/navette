package io.github.jibrilfr.navette.ui

import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color

/** Every color of the app. To change them, only change [dawnLight] and [dawnDark]. */
@Immutable
data class Palette(
    val background: Color,
    val surface: Color,
    /** Behind icons and secondary buttons. */
    val hollow: Color,
    val ink: Color,
    val soft: Color,
    val line: Color,
    val action: Color,
    val onAction: Color,
    /** The color of [action] when it draws thin things on the background: a text, a cursor, a line. */
    val accent: Color,
    val connected: Color,
    val problem: Color,
    val sky: List<Color>,
    val glow: Color,
)

internal val dawnLight =
    Palette(
        background = Color(0xFFFFF8F3),
        surface = Color(0xFFFFFFFF),
        hollow = Color(0xFFFBECE3),
        ink = Color(0xFF161B45),
        soft = Color(0xFF5B5F80),
        line = Color(0xFFEFDCD1),
        action = Color(0xFFFF6B4A),
        onAction = Color(0xFF161B45),
        accent = Color(0xFFBF3A1B),
        connected = Color(0xFF1B8553),
        problem = Color(0xFFA8203A),
        sky = listOf(Color(0xFFC24F4A), Color(0xFF5A3B74), Color(0xFF161B45)),
        glow = Color(0xFFFFC27A),
    )

internal val dawnDark =
    Palette(
        background = Color(0xFF0E1130),
        surface = Color(0xFF191D47),
        hollow = Color(0xFF272C5E),
        ink = Color(0xFFFFF1E8),
        soft = Color(0xFFB7B8D8),
        line = Color(0xFF2D3269),
        action = Color(0xFFFF8465),
        onAction = Color(0xFF161B45),
        accent = Color(0xFFFF8465),
        connected = Color(0xFF5AD69B),
        problem = Color(0xFFFFA3AE),
        sky = listOf(Color(0xFFC9553F), Color(0xFF4A3066), Color(0xFF141942)),
        glow = Color(0xFFE89A5C),
    )

val LocalPalette = staticCompositionLocalOf { dawnLight }
