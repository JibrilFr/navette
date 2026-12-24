package io.github.jibrilfr.navette.ui

import android.content.Context
import android.os.Build
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import androidx.core.content.edit
import io.github.jibrilfr.navette.R

private val outfit =
    FontFamily(
        listOf(FontWeight.Normal, FontWeight.Medium, FontWeight.Bold).map {
            Font(R.font.outfit, it, variationSettings = FontVariation.Settings(FontVariation.weight(it.weight)))
        },
    )

private fun style(
    size: Int,
    lineHeight: Double,
    weight: FontWeight = FontWeight.Normal,
) = TextStyle(fontFamily = outfit, fontSize = size.sp, lineHeight = lineHeight.em, fontWeight = weight)

private val typography =
    Typography(
        headlineLarge = style(34, 1.1, FontWeight.Bold),
        headlineSmall = style(26, 1.2, FontWeight.Bold),
        titleLarge = style(20, 1.3, FontWeight.Medium),
        titleMedium = style(18, 1.3, FontWeight.Bold),
        titleSmall = style(16, 1.3, FontWeight.Medium),
        bodyLarge = style(17, 1.4),
        bodyMedium = style(16, 1.4),
        bodySmall = style(14, 1.4),
        labelLarge = style(17, 1.2, FontWeight.Medium),
        labelMedium = style(14, 1.2, FontWeight.Medium),
        labelSmall = style(12, 1.2, FontWeight.Medium),
    )

/** Navette's theme. Light or dark follows the system, as well as the colors if the person chose it. */
@Composable
fun NavetteTheme(
    usesSystemColors: Boolean = false,
    content: @Composable () -> Unit,
) {
    val isDark = isSystemInDarkTheme()
    val own = if (isDark) dawnDark else dawnLight
    val palette =
        if (usesSystemColors && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            systemPalette(LocalContext.current, isDark, own)
        } else {
            own
        }
    CompositionLocalProvider(LocalPalette provides palette) {
        MaterialTheme(colorScheme = scheme(palette, isDark), typography = typography, content = content)
    }
}

@androidx.annotation.RequiresApi(Build.VERSION_CODES.S)
private fun systemPalette(
    context: Context,
    isDark: Boolean,
    own: Palette,
): Palette {
    val system = if (isDark) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
    return own.copy(
        background = system.background,
        surface = system.surfaceContainerLow,
        hollow = system.secondaryContainer,
        ink = system.onSurface,
        soft = system.onSurfaceVariant,
        line = system.outlineVariant,
        action = system.primary,
        onAction = system.onPrimary,
        accent = system.primary,
        problem = system.error,
    )
}

private fun scheme(
    palette: Palette,
    isDark: Boolean,
): ColorScheme =
    (if (isDark) darkColorScheme() else lightColorScheme()).copy(
        primary = palette.action,
        onPrimary = palette.onAction,
        secondary = palette.ink,
        onSecondary = palette.background,
        secondaryContainer = palette.hollow,
        onSecondaryContainer = palette.ink,
        background = palette.background,
        onBackground = palette.ink,
        surface = palette.background,
        onSurface = palette.ink,
        surfaceVariant = palette.hollow,
        onSurfaceVariant = palette.soft,
        surfaceContainerLow = palette.surface,
        surfaceContainer = palette.surface,
        surfaceContainerHigh = palette.surface,
        surfaceContainerHighest = palette.hollow,
        outline = palette.soft,
        outlineVariant = palette.line,
        error = palette.problem,
    )

private const val PREFERENCES = "appearance"
private const val SYSTEM_COLORS = "system_colors"

fun usesSystemColors(context: Context): Boolean =
    context.getSharedPreferences(PREFERENCES, Context.MODE_PRIVATE).getBoolean(SYSTEM_COLORS, false)

fun setUsesSystemColors(
    context: Context,
    isOn: Boolean,
) = context.getSharedPreferences(PREFERENCES, Context.MODE_PRIVATE).edit { putBoolean(SYSTEM_COLORS, isOn) }
