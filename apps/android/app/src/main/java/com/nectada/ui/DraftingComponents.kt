package com.nectada.ui

import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/**
 * Subtle 40.dp architectural drafting grid backdrop matching HYDE/PureScan.
 */
@Composable
fun DraftingGridBackdrop(
    modifier: Modifier = Modifier,
    cellSize: Dp = 40.dp,
    lineColor: Color = NectAdaColors.InkPrimary.copy(alpha = 0.04f)
) {
    Canvas(modifier = modifier.fillMaxSize().background(NectAdaColors.AppCanvas)) {
        val stepPx = cellSize.toPx()
        val strokePx = 1.dp.toPx() * 0.6f
        var x = 0f
        while (x <= size.width) {
            drawLine(
                color = lineColor,
                start = Offset(x, 0f),
                end = Offset(x, size.height),
                strokeWidth = strokePx
            )
            x += stepPx
        }
        var y = 0f
        while (y <= size.height) {
            drawLine(
                color = lineColor,
                start = Offset(0f, y),
                end = Offset(size.width, y),
                strokeWidth = strokePx
            )
            y += stepPx
        }
    }
}

/**
 * Sharp 0.dp architectural container framed by a 1.dp hairline border and L-shaped corner crop marks.
 */
@Composable
fun DraftingFrame(
    modifier: Modifier = Modifier,
    backgroundColor: Color = NectAdaColors.SurfaceWhite,
    borderColor: Color = NectAdaColors.BorderHairline,
    cropMarkColor: Color = NectAdaColors.InkPrimary,
    tickLength: Dp = 8.dp,
    content: @Composable BoxScope.() -> Unit
) {
    Box(
        modifier = modifier
            .background(backgroundColor)
            .drawWithContent {
                drawContent()
                val stroke = 1.dp.toPx()
                val tickStroke = 1.5.dp.toPx()
                val half = stroke / 2f
                drawRect(
                    color = borderColor,
                    topLeft = Offset(half, half),
                    size = Size(size.width - stroke, size.height - stroke),
                    style = Stroke(width = stroke)
                )
                val t = tickLength.toPx()
                val w = size.width
                val h = size.height
                // Top-left
                drawLine(cropMarkColor, Offset(0f, 0f), Offset(t, 0f), tickStroke)
                drawLine(cropMarkColor, Offset(0f, 0f), Offset(0f, t), tickStroke)
                // Top-right
                drawLine(cropMarkColor, Offset(w - t, 0f), Offset(w, 0f), tickStroke)
                drawLine(cropMarkColor, Offset(w, 0f), Offset(w, t), tickStroke)
                // Bottom-left
                drawLine(cropMarkColor, Offset(0f, h - t), Offset(0f, h), tickStroke)
                drawLine(cropMarkColor, Offset(0f, h), Offset(t, h), tickStroke)
                // Bottom-right
                drawLine(cropMarkColor, Offset(w - t, h), Offset(w, h), tickStroke)
                drawLine(cropMarkColor, Offset(w, h - t), Offset(w, h), tickStroke)
            },
        content = content
    )
}

/**
 * 45-degree rotated emerald live-link diamond indicator.
 */
@Composable
fun LiveDiamond(
    color: Color,
    pulse: Boolean,
    modifier: Modifier = Modifier,
    size: Dp = 8.dp
) {
    val alpha = if (pulse) {
        val transition = rememberInfiniteTransition(label = "liveDiamondPulse")
        val anim by transition.animateFloat(
            initialValue = 1.0f,
            targetValue = 0.35f,
            animationSpec = infiniteRepeatable(
                animation = tween(durationMillis = 850),
                repeatMode = RepeatMode.Reverse
            ),
            label = "liveAlpha"
        )
        anim
    } else {
        1.0f
    }

    Canvas(modifier = modifier.size(size)) {
        val side = this.size.minDimension * 0.72f
        val topLeft = Offset((this.size.width - side) / 2f, (this.size.height - side) / 2f)
        rotate(degrees = 45f) {
            drawRect(
                color = color.copy(alpha = alpha),
                topLeft = topLeft,
                size = Size(side, side)
            )
        }
    }
}
