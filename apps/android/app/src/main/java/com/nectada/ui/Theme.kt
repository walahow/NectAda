package com.nectada.ui

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/**
 * HYDE & PureScan architectural monochrome palette with sharp 0.dp drafting geometry.
 */
object NectAdaColors {
    val AppCanvas = Color(0xFFF5F5F7)
    val SurfaceWhite = Color(0xFFFFFFFF)
    val SurfaceSubtle = Color(0xFFF4F4F5)
    val InkPrimary = Color(0xFF18181B)
    val InkSecondary = Color(0xFF52525B)
    val InkMuted = Color(0xFF71717A)
    val BorderHairline = Color(0xFFD4D4D8)
    val EmeraldLive = Color(0xFF2EB846)
    val EmeraldTint = Color(0xFFEBF9EE)
    val EmeraldBorder = Color(0xFF86EFAC)
    val AmberWarn = Color(0xFFD97706)
    val AmberTint = Color(0xFFFEF3C7)
    val RedAlert = Color(0xFFDC2626)
    val RedTint = Color(0xFFFEE2E2)
    val OledBlack = Color(0xFF000000)
}

private val LightColors = lightColorScheme(
    primary = NectAdaColors.InkPrimary,
    onPrimary = NectAdaColors.SurfaceWhite,
    secondary = NectAdaColors.EmeraldLive,
    onSecondary = NectAdaColors.SurfaceWhite,
    background = NectAdaColors.AppCanvas,
    onBackground = NectAdaColors.InkPrimary,
    surface = NectAdaColors.SurfaceWhite,
    onSurface = NectAdaColors.InkPrimary,
    surfaceVariant = NectAdaColors.SurfaceSubtle,
    onSurfaceVariant = NectAdaColors.InkSecondary,
    outline = NectAdaColors.BorderHairline,
    error = NectAdaColors.RedAlert,
    onError = NectAdaColors.SurfaceWhite
)

private val SharpShapes = Shapes(
    extraSmall = RoundedCornerShape(0.dp),
    small = RoundedCornerShape(0.dp),
    medium = RoundedCornerShape(0.dp),
    large = RoundedCornerShape(0.dp),
    extraLarge = RoundedCornerShape(0.dp)
)

private val ArchitecturalTypography = Typography(
    headlineSmall = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Bold,
        fontSize = 20.sp,
        letterSpacing = 1.6.sp,
        color = NectAdaColors.InkPrimary
    ),
    titleMedium = TextStyle(
        fontFamily = FontFamily.Monospace,
        fontWeight = FontWeight.SemiBold,
        fontSize = 14.sp,
        letterSpacing = 0.6.sp,
        color = NectAdaColors.InkPrimary
    ),
    bodyMedium = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Normal,
        fontSize = 13.sp,
        lineHeight = 18.sp,
        color = NectAdaColors.InkSecondary
    ),
    labelMedium = TextStyle(
        fontFamily = FontFamily.Monospace,
        fontWeight = FontWeight.Medium,
        fontSize = 11.sp,
        letterSpacing = 0.9.sp,
        color = NectAdaColors.InkMuted
    ),
    labelSmall = TextStyle(
        fontFamily = FontFamily.Monospace,
        fontWeight = FontWeight.Medium,
        fontSize = 10.sp,
        letterSpacing = 0.8.sp,
        color = NectAdaColors.InkMuted
    )
)

@Composable
fun NectAdaTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = LightColors,
        shapes = SharpShapes,
        typography = ArchitecturalTypography,
        content = content
    )
}
