package com.nectada.ui

import android.graphics.Bitmap
import android.graphics.BitmapShader
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Shader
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
import androidx.compose.runtime.State
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import kotlin.math.ceil
import kotlin.math.max
import kotlin.math.min

private const val SQRT_2 = 1.4142135f
private const val MAX_DITHER_GRID_DIM = 256

/**
 * Standard 4x4 ordered Bayer threshold matrix (values 0..15).
 */
private val BAYER_4X4 = intArrayOf(
    0, 8, 2, 10,
    12, 4, 14, 6,
    3, 11, 1, 9,
    15, 7, 13, 5
)

enum class DitherFade {
    NONE,
    BOTTOM_RIGHT,
    TOP_RIGHT,
    LEFT_TO_RIGHT,
    RIGHT_TO_LEFT,
    BOTTOM_TO_TOP,
    TOP_TO_BOTTOM
}

/**
 * Lightweight 4x4 ordered Bayer dither texture built once per layout/parameter change inside
 * `drawWithCache` (zero per-frame heap allocations). Uses a 4x4 tiled BitmapShader when
 * `fade == DitherFade.NONE` and a crisp nearest-neighbor Bayer threshold bitmap for directional fades.
 */
fun Modifier.bayerDither(
    dotColor: Color = NectAdaColors.InkMuted,
    alpha: Float = 0.16f,
    pixelSizeDp: Dp = 2.dp,
    fade: DitherFade = DitherFade.NONE
): Modifier = drawWithCache {
    if (size.width < 1f || size.height < 1f || alpha <= 0f) {
        return@drawWithCache onDrawBehind {}
    }

    val cellPx = pixelSizeDp.toPx().coerceAtLeast(1f)
    val argb = dotColor.copy(alpha = (dotColor.alpha * alpha).coerceIn(0f, 1f)).toArgb()

    if (fade == DitherFade.NONE) {
        val pattern = IntArray(16) { idx ->
            if (BAYER_4X4[idx] < 4) argb else 0
        }
        val tileBitmap = Bitmap.createBitmap(pattern, 4, 4, Bitmap.Config.ARGB_8888)
        val shader = BitmapShader(tileBitmap, Shader.TileMode.REPEAT, Shader.TileMode.REPEAT).apply {
            val matrix = Matrix().apply { setScale(cellPx, cellPx) }
            setLocalMatrix(matrix)
        }
        val paint = Paint().apply {
            this.shader = shader
            isFilterBitmap = false
            isAntiAlias = false
        }
        onDrawBehind {
            drawIntoCanvas { canvas ->
                canvas.nativeCanvas.drawRect(0f, 0f, size.width, size.height, paint)
            }
        }
    } else {
        val maxSpan = max(size.width, size.height)
        val effectiveCellPx = max(cellPx, maxSpan / MAX_DITHER_GRID_DIM.toFloat())
        val cols = ceil(size.width / effectiveCellPx).toInt().coerceIn(1, MAX_DITHER_GRID_DIM)
        val rows = ceil(size.height / effectiveCellPx).toInt().coerceIn(1, MAX_DITHER_GRID_DIM)
        val pixels = IntArray(cols * rows)

        val invCols = if (cols > 1) 1f / (cols - 1).toFloat() else 0f
        val invRows = if (rows > 1) 1f / (rows - 1).toFloat() else 0f

        for (y in 0 until rows) {
            val v = if (rows > 1) y * invRows else 1f
            val rowBase = y * cols
            val bayerRow = (y and 3) shl 2
            for (x in 0 until cols) {
                val u = if (cols > 1) x * invCols else 1f
                val g = when (fade) {
                    DitherFade.RIGHT_TO_LEFT -> ((u - 0.18f) / 0.82f).coerceIn(0f, 1f)
                    DitherFade.LEFT_TO_RIGHT -> (((1f - u) - 0.18f) / 0.82f).coerceIn(0f, 1f)
                    DitherFade.BOTTOM_TO_TOP -> ((v - 0.15f) / 0.85f).coerceIn(0f, 1f)
                    DitherFade.TOP_TO_BOTTOM -> (((1f - v) - 0.15f) / 0.85f).coerceIn(0f, 1f)
                    DitherFade.BOTTOM_RIGHT -> (((u * 0.55f + v * 0.45f) - 0.24f) / 0.76f).coerceIn(0f, 1f)
                    DitherFade.TOP_RIGHT -> (((u * 0.55f + (1f - v) * 0.45f) - 0.24f) / 0.76f).coerceIn(0f, 1f)
                    DitherFade.NONE -> 1f
                }
                if (g > 0f) {
                    val density = g * g * 0.56f
                    val threshold = (BAYER_4X4[bayerRow or (x and 3)] + 0.5f) / 16f
                    if (density > threshold) {
                        pixels[rowBase + x] = argb
                    }
                }
            }
        }

        val imageBitmap = Bitmap.createBitmap(pixels, cols, rows, Bitmap.Config.ARGB_8888).asImageBitmap()
        val dstSize = IntSize(
            width = ceil(cols * effectiveCellPx).toInt().coerceAtLeast(1),
            height = ceil(rows * effectiveCellPx).toInt().coerceAtLeast(1)
        )

        onDrawBehind {
            clipRect {
                drawImage(
                    image = imageBitmap,
                    dstOffset = IntOffset.Zero,
                    dstSize = dstSize,
                    filterQuality = FilterQuality.None
                )
            }
        }
    }
}

/**
 * Subtle 40.dp architectural drafting grid backdrop matching HYDE.
 * Caches the grid Path in `drawWithCache` so redraws issue a single drawPath call.
 */
@Composable
fun DraftingGridBackdrop(
    modifier: Modifier = Modifier,
    cellSize: Dp = 40.dp,
    lineColor: Color = NectAdaColors.InkPrimary.copy(alpha = 0.04f)
) {
    Box(
        modifier = modifier
            .fillMaxSize()
            .background(NectAdaColors.AppCanvas)
            .drawWithCache {
                val stepPx = cellSize.toPx().coerceAtLeast(1f)
                val stroke = Stroke(width = 1.dp.toPx() * 0.6f)
                val gridPath = Path().apply {
                    var x = 0f
                    while (x <= size.width) {
                        moveTo(x, 0f)
                        lineTo(x, size.height)
                        x += stepPx
                    }
                    var y = 0f
                    while (y <= size.height) {
                        moveTo(0f, y)
                        lineTo(size.width, y)
                        y += stepPx
                    }
                }
                onDrawBehind {
                    drawPath(path = gridPath, color = lineColor, style = stroke)
                }
            }
    )
}

/**
 * HYDE asymmetric overflowing architectural frame for light surfaces.
 * Top-left and bottom-right hairlines extend noticeably longer than top-right and bottom-left,
 * mirroring the desktop `DraftingFrame.tsx` silhouette.
 */
@Composable
fun DraftingFrame(
    modifier: Modifier = Modifier,
    backgroundColor: Color = NectAdaColors.SurfaceWhite,
    borderColor: Color = NectAdaColors.BorderHairline,
    cropMarkColor: Color = NectAdaColors.BorderOverflow,
    longOverflow: Dp = 10.dp,
    shortOverflow: Dp = 4.dp,
    content: @Composable BoxScope.() -> Unit
) {
    Box(
        modifier = modifier
            .background(backgroundColor)
            .drawWithContent {
                drawContent()
                drawAsymmetricHairlines(
                    borderColor = borderColor,
                    overflowColor = cropMarkColor,
                    longOverflow = longOverflow,
                    shortOverflow = shortOverflow
                )
            },
        content = content
    )
}

/**
 * HYDE asymmetric overflowing architectural frame tuned for softened charcoal OLED Dock surfaces.
 */
@Composable
fun OledDraftingFrame(
    modifier: Modifier = Modifier,
    backgroundColor: Color = DockDarkColors.CardSurface,
    borderColor: Color = DockDarkColors.Border,
    overflowColor: Color = DockDarkColors.OverflowLine,
    longOverflow: Dp = 7.dp,
    shortOverflow: Dp = 3.dp,
    content: @Composable BoxScope.() -> Unit
) {
    Box(
        modifier = modifier
            .background(backgroundColor)
            .drawWithContent {
                drawContent()
                drawAsymmetricHairlines(
                    borderColor = borderColor,
                    overflowColor = overflowColor,
                    longOverflow = longOverflow,
                    shortOverflow = shortOverflow
                )
            },
        content = content
    )
}

private fun DrawScope.drawAsymmetricHairlines(
    borderColor: Color,
    overflowColor: Color,
    longOverflow: Dp,
    shortOverflow: Dp
) {
    val w = size.width
    val h = size.height
    if (w < 1f || h < 1f) return

    val stroke = 1.dp.toPx()
    val half = stroke / 2f
    val longPx = longOverflow.toPx()
    val shortPx = shortOverflow.toPx()
    val cornerKiss = 3.dp.toPx().coerceAtMost(min(w, h) * 0.25f)

    // Clean inner perimeter hairlines
    drawLine(borderColor, Offset(half, half), Offset(w - half, half), stroke)
    drawLine(borderColor, Offset(half, h - half), Offset(w - half, h - half), stroke)
    drawLine(borderColor, Offset(half, half), Offset(half, h - half), stroke)
    drawLine(borderColor, Offset(w - half, half), Offset(w - half, h - half), stroke)

    // Asymmetric overflowing extensions (TL & BR long, TR & BL short) + crisp corner intersections
    // Top-left (long left, long up)
    drawLine(overflowColor, Offset(-longPx, half), Offset(half + cornerKiss, half), stroke)
    drawLine(overflowColor, Offset(half, -longPx), Offset(half, half + cornerKiss), stroke)

    // Top-right (short right, short up)
    drawLine(overflowColor, Offset(w - half - cornerKiss, half), Offset(w + shortPx, half), stroke)
    drawLine(overflowColor, Offset(w - half, -shortPx), Offset(w - half, half + cornerKiss), stroke)

    // Bottom-left (short left, short down)
    drawLine(overflowColor, Offset(-shortPx, h - half), Offset(half + cornerKiss, h - half), stroke)
    drawLine(overflowColor, Offset(half, h - half - cornerKiss), Offset(half, h + shortPx), stroke)

    // Bottom-right (long right, long down)
    drawLine(overflowColor, Offset(w - half - cornerKiss, h - half), Offset(w + longPx, h - half), stroke)
    drawLine(overflowColor, Offset(w - half, h - half - cornerKiss), Offset(w - half, h + longPx), stroke)
}

/**
 * Faithful Compose rendering of NectAda's asymmetric double-diamond link mark (`favicon.svg`).
 * Left large diamond represents the PC node (emerald when active); right compact diamond represents
 * the Phone node (brand yellow when active); center bridge turns emerald when linked.
 * Zero per-frame heap allocations inside draw scope.
 */
@Composable
fun NectAdaLinkIcon(
    pcActive: Boolean,
    phoneActive: Boolean,
    linked: Boolean,
    modifier: Modifier = Modifier,
    width: Dp = 42.dp,
    height: Dp = 26.dp,
    darkBackground: Boolean = false
) {
    val pulseState: State<Float>? = if (linked) {
        val transition = rememberInfiniteTransition(label = "nectAdaLinkPulse")
        transition.animateFloat(
            initialValue = 0.28f,
            targetValue = 0.14f,
            animationSpec = infiniteRepeatable(
                animation = tween(durationMillis = 1200),
                repeatMode = RepeatMode.Reverse
            ),
            label = "linkHaloAlpha"
        )
    } else {
        null
    }

    Canvas(modifier = modifier.size(width = width, height = height)) {
        val viewW = 120f
        val viewH = 68f
        val scale = min(size.width / viewW, size.height / viewH)
        val ox = (size.width - viewW * scale) * 0.5f
        val oy = (size.height - viewH * scale) * 0.5f

        fun sx(v: Float): Float = ox + v * scale
        fun sy(v: Float): Float = oy + v * scale

        fun drawDiamond(cx: Float, cy: Float, radius: Float, color: Color) {
            val side = radius * scale * SQRT_2
            val px = sx(cx)
            val py = sy(cy)
            rotate(degrees = 45f, pivot = Offset(px, py)) {
                drawRect(
                    color = color,
                    topLeft = Offset(px - side * 0.5f, py - side * 0.5f),
                    size = Size(side, side)
                )
            }
        }

        val haloAlpha = pulseState?.value ?: 0.22f
        val keylineColor = if (darkBackground) {
            DockDarkColors.Canvas.copy(alpha = 0.95f)
        } else {
            NectAdaColors.InkPrimary.copy(alpha = 0.88f)
        }
        val activeFrameColor = if (darkBackground) DockDarkColors.InkStrong else NectAdaColors.SurfaceWhite
        val inactiveFrameColor = if (darkBackground) Color(0xFF454552) else Color(0xFFE2E2E7)
        val activeWellColor = Color(0xFF151519)
        val inactiveWellColor = if (darkBackground) Color(0xFF1F1F28) else Color(0xFF4B4B55)
        val inactiveCoreColor = if (darkBackground) Color(0xFF565664) else Color(0xFF9CA3AF)
        val stubColor = if (darkBackground) {
            DockDarkColors.InkMuted.copy(alpha = 0.55f)
        } else {
            NectAdaColors.InkMuted.copy(alpha = 0.65f)
        }

        // Outer translucent halos (only drawn for active nodes)
        if (pcActive) {
            drawDiamond(36f, 34f, 34f, NectAdaColors.EmeraldLive.copy(alpha = haloAlpha))
        }
        if (phoneActive) {
            drawDiamond(94f, 34f, 22f, NectAdaColors.YellowWarn.copy(alpha = haloAlpha + 0.04f))
        }

        // Side terminal stubs tucked behind outer diamond tips
        drawRect(
            color = stubColor,
            topLeft = Offset(sx(0f), sy(31.5f)),
            size = Size(11f * scale, 5f * scale)
        )
        drawRect(
            color = stubColor,
            topLeft = Offset(sx(109f), sy(31.5f)),
            size = Size(11f * scale, 5f * scale)
        )

        // Center horizontal connector bridge (capped cleanly by both diamond frames drawn on top)
        drawRect(
            color = if (linked) keylineColor else stubColor.copy(alpha = 0.45f),
            topLeft = Offset(sx(57f), sy(29.4f)),
            size = Size(26f * scale, 9.2f * scale)
        )
        drawRect(
            color = when {
                linked -> NectAdaColors.EmeraldLive
                darkBackground -> DockDarkColors.OffDot
                else -> Color(0xFFA1A1AA)
            },
            topLeft = Offset(sx(57f), sy(31f)),
            size = Size(26f * scale, 6f * scale)
        )

        // Left LARGE diamond (PC node)
        drawDiamond(36f, 34f, 28.8f, if (pcActive) keylineColor else keylineColor.copy(alpha = 0.45f))
        drawDiamond(36f, 34f, 27.0f, if (pcActive) activeFrameColor else inactiveFrameColor)
        drawDiamond(36f, 34f, 20.5f, if (pcActive) activeWellColor else inactiveWellColor)
        drawDiamond(36f, 34f, 9.2f, if (pcActive) NectAdaColors.EmeraldLive else inactiveCoreColor)

        // Right COMPACT diamond (Phone node)
        drawDiamond(94f, 34f, 18.6f, if (phoneActive) keylineColor else keylineColor.copy(alpha = 0.45f))
        drawDiamond(94f, 34f, 17.0f, if (phoneActive) activeFrameColor else inactiveFrameColor)
        drawDiamond(94f, 34f, 11.6f, if (phoneActive) activeWellColor else inactiveWellColor)
        drawDiamond(94f, 34f, 5.8f, if (phoneActive) NectAdaColors.YellowWarn else inactiveCoreColor)
    }
}

/**
 * 45-degree rotated live-link diamond indicator.
 * Reads animation state strictly inside the Canvas draw scope to skip composition/layout per frame.
 */
@Composable
fun LiveDiamond(
    color: Color,
    pulse: Boolean,
    modifier: Modifier = Modifier,
    size: Dp = 8.dp
) {
    val animState: State<Float>? = if (pulse) {
        val transition = rememberInfiniteTransition(label = "liveDiamondPulse")
        transition.animateFloat(
            initialValue = 1.0f,
            targetValue = 0.35f,
            animationSpec = infiniteRepeatable(
                animation = tween(durationMillis = 850),
                repeatMode = RepeatMode.Reverse
            ),
            label = "liveAlpha"
        )
    } else {
        null
    }

    Canvas(modifier = modifier.size(size)) {
        val currentAlpha = animState?.value ?: 1.0f
        val side = this.size.minDimension * 0.72f
        val topLeft = Offset((this.size.width - side) / 2f, (this.size.height - side) / 2f)
        rotate(degrees = 45f) {
            drawRect(
                color = color.copy(alpha = currentAlpha),
                topLeft = topLeft,
                size = Size(side, side)
            )
        }
    }
}
