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
 * Eye-friendly HYDE architectural light palette with sharp 0.dp drafting geometry.
 * Avoids harsh pure #FFFFFF / #000000 glare to minimize eye fatigue, and replaces
 * harsh red error tones with brand yellow caution accents.
 */
object NectAdaColors {
    val AppCanvas = Color(0xFFF3F3F5)
    val SurfaceWhite = Color(0xFFFAFAFB)
    val SurfaceSubtle = Color(0xFFEFEFF2)

    val InkPrimary = Color(0xFF1C1C21)
    val InkSecondary = Color(0xFF52525B)
    val InkMuted = Color(0xFF71717A)
    val SoftOnDark = Color(0xFFF4F4F5)

    val BorderHairline = Color(0xFFD4D4D8)
    val BorderOverflow = Color(0xFFA1A1AA)

    val EmeraldLive = Color(0xFF2EB846)
    val EmeraldDeep = Color(0xFF1F7A31)
    val EmeraldTint = Color(0xFFEBF7EE)
    val EmeraldBorder = Color(0xFF7AD68C)

    val YellowWarn = Color(0xFFEAB308)
    val YellowInk = Color(0xFF926008)
    val YellowTint = Color(0xFFFEF9E3)
    val YellowBorder = Color(0xFFE5B928)

    val AmberWarn = YellowWarn
    val AmberTint = YellowTint

    val OledBlack = Color(0xFF0A0A0D)
    val CharcoalButton = Color(0xFF1A1A1F)
}

/**
 * Eye-friendly softened charcoal palette shared across OLED Dock & dark architectural screens.
 */
object DockDarkColors {
    val Canvas = Color(0xFF0A0A0D)
    val CardSurface = Color(0xFF111116)
    val CardHeader = Color(0xFF16161D)
    val SurfacePressed = Color(0xFF1C1C24)

    val Border = Color(0xFF262630)
    val BorderSubtle = Color(0xFF1D1D25)
    val OverflowLine = Color(0xFF3E3E4C)

    val InkStrong = Color(0xFFD4D4D8)
    val InkPrimary = Color(0xFFA1A1AA)
    val InkMuted = Color(0xFF636370)
    val InkDim = Color(0xFF3E3E4A)

    val LiveGreen = Color(0xFF2EB846)
    val LiveGreenMuted = Color(0xFF239E3B)
    val LiveBorder = Color(0xFF1E572A)
    val LiveSurface = Color(0xFF0D1910)

    val Yellow = Color(0xFFEAB308)
    val YellowBorder = Color(0xFF634E14)
    val YellowSurface = Color(0xFF1A1609)

    val Gold = Color(0xFFC9B269)
    val GoldBorder = Color(0xFF5A4E27)
    val GoldSurface = Color(0xFF17140A)

    val Cyan = Color(0xFF49ADC9)
    val CyanBorder = Color(0xFF1F4B58)
    val CyanSurface = Color(0xFF0A161A)

    val OffDot = Color(0xFF32323C)
}

private val LightColors = lightColorScheme(
    primary = NectAdaColors.InkPrimary,
    onPrimary = NectAdaColors.SoftOnDark,
    secondary = NectAdaColors.EmeraldLive,
    onSecondary = NectAdaColors.SoftOnDark,
    background = NectAdaColors.AppCanvas,
    onBackground = NectAdaColors.InkPrimary,
    surface = NectAdaColors.SurfaceWhite,
    onSurface = NectAdaColors.InkPrimary,
    surfaceVariant = NectAdaColors.SurfaceSubtle,
    onSurfaceVariant = NectAdaColors.InkSecondary,
    outline = NectAdaColors.BorderHairline,
    error = NectAdaColors.YellowWarn,
    onError = NectAdaColors.InkPrimary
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
        fontWeight = FontWeight.Black,
        fontSize = 22.sp,
        letterSpacing = 1.8.sp,
        color = NectAdaColors.InkPrimary
    ),
    titleMedium = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.ExtraBold,
        fontSize = 15.sp,
        letterSpacing = 1.2.sp,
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
