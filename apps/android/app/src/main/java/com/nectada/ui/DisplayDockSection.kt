package com.nectada.ui

import android.content.Context
import android.os.SystemClock
import android.view.SurfaceHolder
import android.view.SurfaceView
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredHeight
import androidx.compose.foundation.layout.requiredWidth
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import com.nectada.display.DisplayDecoder
import com.nectada.net.HidButton
import com.nectada.net.TouchPhase
import com.nectada.service.LinkForegroundService
import com.nectada.service.LinkUiState
import kotlinx.coroutines.delay
import java.util.Locale
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.roundToInt

private val DisplayPillBg = Color(0xE60D0D12)
private val DisplayStartPressedBg = Color(0xFF132A18)

enum class DisplayScaleMode(val label: String) {
    FIT("FIT"),
    FILL("FILL");

    fun next(): DisplayScaleMode = when (this) {
        FIT -> FILL
        FILL -> FIT
    }
}

private object DisplayPillPrefsStore {
    private const val PREFS_NAME = "nectada_display_pill_prefs"
    private const val KEY_NORM_X = "pill_norm_x"
    private const val KEY_NORM_Y = "pill_norm_y"

    fun load(context: Context): Pair<Float, Float> {
        val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        val nx = prefs.getFloat(KEY_NORM_X, 1f).takeIf { it.isFinite() }?.coerceIn(0f, 1f) ?: 1f
        val ny = prefs.getFloat(KEY_NORM_Y, 0f).takeIf { it.isFinite() }?.coerceIn(0f, 1f) ?: 0f
        return nx to ny
    }

    fun save(context: Context, normX: Float, normY: Float) {
        val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        prefs.edit()
            .putFloat(KEY_NORM_X, normX.coerceIn(0f, 1f))
            .putFloat(KEY_NORM_Y, normY.coerceIn(0f, 1f))
            .apply()
    }
}

enum class DisplayTouchMode(val label: String) {
    TOUCH("TOUCH"),
    TRACKPAD("TRACKPAD"),
    VIEW_ONLY("VIEW");

    fun next(): DisplayTouchMode = when (this) {
        TOUCH -> TRACKPAD
        TRACKPAD -> VIEW_ONLY
        VIEW_ONLY -> TOUCH
    }
}

data class VideoViewport(
    val left: Float,
    val top: Float,
    val width: Float,
    val height: Float
)

/**
 * Pure aspect-ratio viewport calculator for FIT (letterbox) and FILL (edge-to-edge crop) modes.
 */
fun computeVideoViewport(
    containerW: Float,
    containerH: Float,
    videoW: Int,
    videoH: Int,
    scaleMode: DisplayScaleMode
): VideoViewport {
    if (containerW <= 0f || containerH <= 0f || videoW <= 0 || videoH <= 0) {
        return VideoViewport(0f, 0f, containerW.coerceAtLeast(0f), containerH.coerceAtLeast(0f))
    }
    val vw = videoW.toFloat()
    val vh = videoH.toFloat()
    val scale = when (scaleMode) {
        DisplayScaleMode.FIT -> minOf(containerW / vw, containerH / vh)
        DisplayScaleMode.FILL -> maxOf(containerW / vw, containerH / vh)
    }
    val outW = vw * scale
    val outH = vh * scale
    return VideoViewport(
        left = (containerW - outW) * 0.5f,
        top = (containerH - outH) * 0.5f,
        width = outW,
        height = outH
    )
}

/**
 * Maps a touch position in container pixel coordinates to unsigned 16-bit normalized `(0..65535)`
 * coordinates relative to [viewport]. Returns `null` when [clampOutside] is false and the touch
 * falls inside black letterbox bars outside [viewport].
 */
fun mapTouchToNormalized(
    xPx: Float,
    yPx: Float,
    viewport: VideoViewport,
    clampOutside: Boolean
): Pair<Int, Int>? {
    if (viewport.width <= 0f || viewport.height <= 0f) return null
    val u = (xPx - viewport.left) / viewport.width
    val v = (yPx - viewport.top) / viewport.height
    if (!clampOutside && (u < 0f || u > 1f || v < 0f || v > 1f)) {
        return null
    }
    val xNorm = (u.coerceIn(0f, 1f) * 65_535f).roundToInt().coerceIn(0, 65_535)
    val yNorm = (v.coerceIn(0f, 1f) * 65_535f).roundToInt().coerceIn(0, 65_535)
    return xNorm to yNorm
}

interface DirectTouchCallbacks {
    fun onMouseMoveAbs(xNorm: Int, yNorm: Int)
    fun onMouseButton(button: HidButton, pressed: Boolean)
    fun onMouseWheel(deltaX: Int, deltaY: Int)
    fun onHapticTap()
    fun onHapticConfirm()
}

/**
 * Pure-Kotlin direct-touchscreen gesture state machine for Extended Display mode:
 * - 1-finger tap -> absolute move + Left click
 * - 1-finger drag (> 10 dp) -> absolute move + Left button hold drag -> Left release
 * - 1-finger long press (>= 450 ms stationary) -> absolute move + Right click
 * - 2-finger tap -> Right click at centroid
 * - 2-finger drag -> smooth 2-axis scroll at centroid (natural touch scroll direction)
 */
class DisplayDirectTouchEngine(
    private val callbacks: DirectTouchCallbacks
) {
    private var active = false
    private var startMs = 0L
    private var maxFingers = 0
    private var maxTravelDp = 0f
    private var draggingLeft = false
    private var longPressFired = false
    private var scrollStarted = false
    private var scrollRemX = 0f
    private var scrollRemY = 0f

    private val initialPoints = LinkedHashMap<Long, TouchSample>()
    private val prevPoints = LinkedHashMap<Long, TouchSample>()
    private var lastValidNorm: Pair<Int, Int>? = null

    fun onFrame(
        pointers: List<TouchSample>,
        timestampMs: Long,
        density: Float,
        viewport: VideoViewport
    ) {
        val safeDensity = density.coerceAtLeast(0.5f)
        if (pointers.isEmpty()) {
            if (!active) return
            finishGesture(timestampMs)
            return
        }

        if (!active) {
            val first = pointers[0]
            val norm = mapTouchToNormalized(first.xPx, first.yPx, viewport, clampOutside = false)
            if (pointers.size == 1 && norm == null) {
                return
            }
            active = true
            startMs = timestampMs
            maxFingers = pointers.size
            maxTravelDp = 0f
            draggingLeft = false
            longPressFired = false
            scrollStarted = false
            scrollRemX = 0f
            scrollRemY = 0f
            initialPoints.clear()
            prevPoints.clear()
            for (p in pointers) {
                initialPoints[p.id] = p
                prevPoints[p.id] = p
            }
            lastValidNorm = norm ?: mapTouchToNormalized(first.xPx, first.yPx, viewport, clampOutside = true)
            return
        }

        if (pointers.size > maxFingers) {
            maxFingers = pointers.size
            if (draggingLeft) {
                draggingLeft = false
                callbacks.onMouseButton(HidButton.LEFT, false)
            }
        }

        for (p in pointers) {
            val init = initialPoints.getOrPut(p.id) { p }
            val d = hypot((p.xPx - init.xPx) / safeDensity, (p.yPx - init.yPx) / safeDensity)
            if (d > maxTravelDp) maxTravelDp = d
        }

        if (pointers.size == 1 && maxFingers == 1) {
            val p = pointers[0]
            val norm = mapTouchToNormalized(p.xPx, p.yPx, viewport, clampOutside = true)
            if (norm != null) {
                lastValidNorm = norm
                val elapsed = (timestampMs - startMs).coerceAtLeast(0L)
                if (!longPressFired) {
                    if (!draggingLeft && maxTravelDp > DRAG_SLOP_DP) {
                        draggingLeft = true
                        val init = initialPoints[p.id] ?: p
                        val initNorm = mapTouchToNormalized(init.xPx, init.yPx, viewport, clampOutside = true) ?: norm
                        callbacks.onMouseMoveAbs(initNorm.first, initNorm.second)
                        callbacks.onMouseButton(HidButton.LEFT, true)
                        callbacks.onMouseMoveAbs(norm.first, norm.second)
                    } else if (draggingLeft) {
                        callbacks.onMouseMoveAbs(norm.first, norm.second)
                    } else if (elapsed >= LONG_PRESS_MS && maxTravelDp <= DRAG_SLOP_DP) {
                        longPressFired = true
                        callbacks.onMouseMoveAbs(norm.first, norm.second)
                        callbacks.onMouseButton(HidButton.RIGHT, true)
                        callbacks.onMouseButton(HidButton.RIGHT, false)
                        callbacks.onHapticConfirm()
                    }
                }
            }
        } else if (pointers.size == 2 && prevPoints.size == 2) {
            val p0 = pointers[0]
            val p1 = pointers[1]
            val prev0 = prevPoints[p0.id]
            val prev1 = prevPoints[p1.id]
            if (prev0 != null && prev1 != null) {
                val prevCx = (prev0.xPx + prev1.xPx) * 0.5f
                val prevCy = (prev0.yPx + prev1.yPx) * 0.5f
                val currCx = (p0.xPx + p1.xPx) * 0.5f
                val currCy = (p0.yPx + p1.yPx) * 0.5f
                val norm = mapTouchToNormalized(currCx, currCy, viewport, clampOutside = true)
                if (norm != null) {
                    lastValidNorm = norm
                    if (!scrollStarted && maxTravelDp > SCROLL_START_DP) {
                        scrollStarted = true
                        callbacks.onMouseMoveAbs(norm.first, norm.second)
                    }
                }
                if (scrollStarted) {
                    var dxDp = (currCx - prevCx) / safeDensity
                    var dyDp = (currCy - prevCy) / safeDensity
                    if (abs(dyDp) > abs(dxDp) * 1.8f) dxDp = 0f
                    else if (abs(dxDp) > abs(dyDp) * 1.8f) dyDp = 0f

                    // Direct touchscreen uses natural scroll (drag content down -> scroll up)
                    scrollRemX -= dxDp * SCROLL_GAIN
                    scrollRemY += dyDp * SCROLL_GAIN
                    val wx = scrollRemX.toInt()
                    val wy = scrollRemY.toInt()
                    if (wx != 0 || wy != 0) {
                        scrollRemX -= wx
                        scrollRemY -= wy
                        callbacks.onMouseWheel(wx, wy)
                    }
                }
            }
        }

        prevPoints.clear()
        for (p in pointers) {
            prevPoints[p.id] = p
        }
    }

    fun reset() {
        if (draggingLeft) {
            draggingLeft = false
            callbacks.onMouseButton(HidButton.LEFT, false)
        }
        clearState()
    }

    private fun finishGesture(timestampMs: Long) {
        val duration = (timestampMs - startMs).coerceAtLeast(0L)
        val fingers = maxFingers
        val travel = maxTravelDp
        val wasDrag = draggingLeft
        val wasLong = longPressFired
        val wasScroll = scrollStarted
        val norm = lastValidNorm

        clearState()

        if (wasDrag) {
            callbacks.onMouseButton(HidButton.LEFT, false)
            return
        }
        if (wasLong || wasScroll || norm == null) {
            return
        }

        if (fingers == 1 && duration <= TAP_1F_MAX_MS && travel <= DRAG_SLOP_DP) {
            callbacks.onMouseMoveAbs(norm.first, norm.second)
            callbacks.onMouseButton(HidButton.LEFT, true)
            callbacks.onMouseButton(HidButton.LEFT, false)
            callbacks.onHapticTap()
        } else if (fingers == 2 && duration <= TAP_2F_MAX_MS && travel <= TAP_2F_SLOP_DP) {
            callbacks.onMouseMoveAbs(norm.first, norm.second)
            callbacks.onMouseButton(HidButton.RIGHT, true)
            callbacks.onMouseButton(HidButton.RIGHT, false)
            callbacks.onHapticTap()
        }
    }

    private fun clearState() {
        active = false
        startMs = 0L
        maxFingers = 0
        maxTravelDp = 0f
        draggingLeft = false
        longPressFired = false
        scrollStarted = false
        scrollRemX = 0f
        scrollRemY = 0f
        initialPoints.clear()
        prevPoints.clear()
        lastValidNorm = null
    }

    companion object {
        private const val DRAG_SLOP_DP = 10f
        private const val TAP_2F_SLOP_DP = 14f
        private const val SCROLL_START_DP = 8f
        private const val SCROLL_GAIN = 3.2f
        private const val TAP_1F_MAX_MS = 220L
        private const val TAP_2F_MAX_MS = 240L
        private const val LONG_PRESS_MS = 450L
    }
}

interface NativeTouchCallbacks {
    fun onTouchContact(contactId: Int, phase: TouchPhase, xNorm: Int, yNorm: Int)
    fun onHapticTap()
}

/**
 * Pure-Kotlin multi-touch contact mapper for Windows native `PT_TOUCH` injection:
 * - Maps arbitrary Android [TouchSample.id]s into compact slots `0..4` (`MAX_CONTACTS = 5`).
 * - Rejects new fingers starting outside the letterboxed [VideoViewport] (`FIT` bars),
 *   while clamping already-active contacts to `(0..65535)` when dragged to the bezel.
 * - Emits exact [TouchPhase.DOWN] / [TouchPhase.MOVE] / [TouchPhase.UP] / [TouchPhase.CANCEL]
 *   transitions without ever sending Windows mouse clicks (preventing accidental clicks on Screen 1).
 */
class DisplayNativeTouchEngine(
    private val callbacks: NativeTouchCallbacks
) {
    private data class ActiveSlot(
        val slotId: Int,
        var lastX: Int,
        var lastY: Int
    )

    private val activeByPointer = LinkedHashMap<Long, ActiveSlot>()
    private val usedSlots = BooleanArray(MAX_CONTACTS)

    fun onFrame(pointers: List<TouchSample>, viewport: VideoViewport) {
        val presentIds = HashSet<Long>(pointers.size * 2)
        for (p in pointers) {
            presentIds.add(p.id)
        }

        // 1. Lift any pointer that disappeared since the previous frame.
        val toRemove = ArrayList<Long>()
        for ((pointerId, slot) in activeByPointer) {
            if (pointerId !in presentIds) {
                callbacks.onTouchContact(slot.slotId, TouchPhase.UP, slot.lastX, slot.lastY)
                usedSlots[slot.slotId] = false
                toRemove.add(pointerId)
            }
        }
        for (id in toRemove) {
            activeByPointer.remove(id)
        }

        // 2. Process currently pressed pointers (DOWN for new, MOVE for moved).
        for (p in pointers) {
            val existing = activeByPointer[p.id]
            if (existing != null) {
                val norm = mapTouchToNormalized(p.xPx, p.yPx, viewport, clampOutside = true) ?: continue
                if (norm.first != existing.lastX || norm.second != existing.lastY) {
                    existing.lastX = norm.first
                    existing.lastY = norm.second
                    callbacks.onTouchContact(existing.slotId, TouchPhase.MOVE, norm.first, norm.second)
                }
            } else {
                val norm = mapTouchToNormalized(p.xPx, p.yPx, viewport, clampOutside = false) ?: continue
                val freeSlot = allocSlot() ?: continue
                val hadNone = activeByPointer.isEmpty()
                activeByPointer[p.id] = ActiveSlot(freeSlot, norm.first, norm.second)
                callbacks.onTouchContact(freeSlot, TouchPhase.DOWN, norm.first, norm.second)
                if (hadNone) {
                    callbacks.onHapticTap()
                }
            }
        }
    }

    fun reset() {
        if (activeByPointer.isEmpty()) return
        for (slot in activeByPointer.values) {
            callbacks.onTouchContact(slot.slotId, TouchPhase.CANCEL, slot.lastX, slot.lastY)
            usedSlots[slot.slotId] = false
        }
        activeByPointer.clear()
    }

    private fun allocSlot(): Int? {
        for (i in 0 until MAX_CONTACTS) {
            if (!usedSlots[i]) {
                usedSlots[i] = true
                return i
            }
        }
        return null
    }

    companion object {
        const val MAX_CONTACTS = 5
    }
}

@Composable
internal fun DisplayDockSection(
    state: LinkUiState,
    topBar: @Composable () -> Unit,
    modeDropdown: @Composable () -> Unit,
    inputConfig: InputPadConfig,
    onHidMouseMove: (Int, Int) -> Unit,
    onHidMouseMoveAbs: (Int, Int) -> Unit,
    onHidTouchContact: (Int, TouchPhase, Int, Int) -> Unit,
    onHidMouseButton: (HidButton, Boolean) -> Unit,
    onHidMouseWheel: (Int, Int) -> Unit,
    onHidReleaseAll: () -> Unit,
    onRequestKeyframe: () -> Unit,
    onSetDisplayActive: (Boolean) -> Unit,
    onExit: () -> Unit
) {
    val context = LocalContext.current
    val view = LocalView.current
    val density = LocalDensity.current.density

    var scaleMode by remember { mutableStateOf(DisplayScaleMode.FIT) }
    var touchMode by remember { mutableStateOf(DisplayTouchMode.TOUCH) }
    var pillExpanded by remember { mutableStateOf(false) }
    var pillInteractionTick by remember { mutableIntStateOf(0) }
    var decoderError by remember { mutableStateOf<String?>(null) }
    val initialPillPos = remember(context) { DisplayPillPrefsStore.load(context) }
    var pillNormX by remember { mutableFloatStateOf(initialPillPos.first) }
    var pillNormY by remember { mutableFloatStateOf(initialPillPos.second) }
    var pillSizePx by remember { mutableStateOf(IntSize.Zero) }
    var pillDragging by remember { mutableStateOf(false) }
    var pillIdleDimmed by remember { mutableStateOf(false) }
    var absorbingDismissGesture by remember { mutableStateOf(false) }

    val curOnMove by rememberUpdatedState(onHidMouseMove)
    val curOnMoveAbs by rememberUpdatedState(onHidMouseMoveAbs)
    val curOnTouchContact by rememberUpdatedState(onHidTouchContact)
    val curOnButton by rememberUpdatedState(onHidMouseButton)
    val curOnWheel by rememberUpdatedState(onHidMouseWheel)
    val curOnReleaseAll by rememberUpdatedState(onHidReleaseAll)
    val curOnRequestKeyframe by rememberUpdatedState(onRequestKeyframe)
    val curLinked by rememberUpdatedState(state.isLinked)
    val curTouchMode by rememberUpdatedState(touchMode)
    val curInputConfig by rememberUpdatedState(inputConfig)

    val decoder = remember {
        DisplayDecoder(
            onRequestKeyframe = { curOnRequestKeyframe() },
            onError = { msg -> decoderError = msg }
        )
    }

    val directTouchEngine = remember {
        DisplayDirectTouchEngine(
            object : DirectTouchCallbacks {
                override fun onMouseMoveAbs(xNorm: Int, yNorm: Int) {
                    if (curLinked) curOnMoveAbs(xNorm, yNorm)
                }

                override fun onMouseButton(button: HidButton, pressed: Boolean) {
                    if (curLinked) curOnButton(button, pressed)
                }

                override fun onMouseWheel(deltaX: Int, deltaY: Int) {
                    if (curLinked) curOnWheel(deltaX, deltaY)
                }

                override fun onHapticTap() {
                    view.performNectAdaTapHaptic()
                }

                override fun onHapticConfirm() {
                    view.performNectAdaConfirmHaptic()
                }
            }
        )
    }

    val nativeTouchEngine = remember {
        DisplayNativeTouchEngine(
            object : NativeTouchCallbacks {
                override fun onTouchContact(
                    contactId: Int,
                    phase: TouchPhase,
                    xNorm: Int,
                    yNorm: Int
                ) {
                    if (curLinked) curOnTouchContact(contactId, phase, xNorm, yNorm)
                }

                override fun onHapticTap() {
                    view.performNectAdaTapHaptic()
                }
            }
        )
    }

    val trackpadEngine = remember {
        TouchpadGestureEngine(
            object : TouchpadCallbacks {
                override fun onMouseMove(dx: Int, dy: Int) {
                    if (curLinked) curOnMove(dx, dy)
                }

                override fun onMouseButton(button: HidButton, pressed: Boolean) {
                    if (curLinked) curOnButton(button, pressed)
                }

                override fun onMouseWheel(deltaX: Int, deltaY: Int) {
                    if (curLinked) curOnWheel(deltaX, deltaY)
                }

                override fun onHapticTap() {
                    view.performNectAdaTapHaptic()
                }
            }
        )
    }

    DisposableEffect(Unit) {
        LinkForegroundService.registerDisplayFrameListener { annexB, length, tsUs, isKey, isHevc ->
            decoder.submitAccessUnit(annexB, length, tsUs, isKey, isHevc)
        }
        onDispose {
            LinkForegroundService.unregisterDisplayFrameListener()
            nativeTouchEngine.reset()
            directTouchEngine.reset()
            trackpadEngine.reset()
            curOnReleaseAll()
            decoder.release()
        }
    }

    val disp = state.display
    LaunchedEffect(disp.active, disp.width, disp.height, disp.fps, disp.codec, state.isLinked) {
        if (state.isLinked && disp.active) {
            decoderError = null
            decoder.configure(disp.width, disp.height, disp.fps, disp.codec)
            curOnRequestKeyframe()
        } else {
            absorbingDismissGesture = false
            decoder.stop()
            nativeTouchEngine.reset()
            directTouchEngine.reset()
            trackpadEngine.reset()
        }
    }

    // Auto-collapse expanded floating pill after 3.2s of inactivity while streaming (paused while dragging).
    LaunchedEffect(pillExpanded, pillInteractionTick, pillDragging, disp.active) {
        if (pillExpanded && disp.active && !pillDragging) {
            delay(3_200L)
            pillExpanded = false
        }
    }

    // Fade collapsed pill down to a subtle ghost after 3.0s idle so it never distracts on screen.
    LaunchedEffect(pillExpanded, pillDragging, pillInteractionTick, disp.active) {
        if (!disp.active || pillExpanded || pillDragging) {
            pillIdleDimmed = false
            return@LaunchedEffect
        }
        pillIdleDimmed = false
        delay(3_000L)
        pillIdleDimmed = true
    }

    val collapsedPillAlpha by animateFloatAsState(
        targetValue = when {
            pillDragging -> 0.96f
            pillIdleDimmed -> 0.16f
            else -> 0.88f
        },
        animationSpec = tween(durationMillis = if (pillIdleDimmed) 650 else 160),
        label = "displayPillAlpha"
    )

    if (!disp.active || !state.isLinked) {
        // Standby architectural screen: clean overflowing drafting frame + Brand Green action trigger
        val startInteraction = remember { MutableInteractionSource() }
        val startPressed by startInteraction.collectIsPressedAsState()
        val startScale by animateFloatAsState(
            targetValue = if (startPressed) 0.96f else 1f,
            animationSpec = tween(durationMillis = 60),
            label = "displayStartScale"
        )
        val tickColor = if (state.isLinked) DockDarkColors.LiveBorder else DockDarkColors.Border

        Column(
            modifier = Modifier
                .fillMaxSize()
                .background(DockDarkColors.Canvas),
            verticalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            topBar()

            OledDraftingFrame(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f),
                backgroundColor = DockDarkColors.CardSurface,
                borderColor = if (state.isLinked) DockDarkColors.LiveBorder else DockDarkColors.Border,
                overflowColor = if (state.isLinked) {
                    DockDarkColors.LiveGreen.copy(alpha = 0.72f)
                } else {
                    DockDarkColors.OverflowLine
                },
                longOverflow = 7.dp,
                shortOverflow = 3.dp
            ) {
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .bayerDither(
                            dotColor = if (state.isLinked) DockDarkColors.LiveGreen else DockDarkColors.InkMuted,
                            alpha = 0.08f,
                            pixelSizeDp = 2.dp,
                            fade = DitherFade.BOTTOM_RIGHT
                        )
                        .drawBehind {
                            val inset = 14.dp.toPx()
                            val arm = 12.dp.toPx()
                            val stroke = 1.dp.toPx()
                            val w = size.width
                            val h = size.height
                            if (w > inset * 2f + arm * 2f && h > inset * 2f + arm * 2f) {
                                // Top-left viewfinder bracket
                                drawLine(tickColor, Offset(inset, inset), Offset(inset + arm, inset), stroke)
                                drawLine(tickColor, Offset(inset, inset), Offset(inset, inset + arm), stroke)
                                // Top-right viewfinder bracket
                                drawLine(tickColor, Offset(w - inset - arm, inset), Offset(w - inset, inset), stroke)
                                drawLine(tickColor, Offset(w - inset, inset), Offset(w - inset, inset + arm), stroke)
                                // Bottom-left viewfinder bracket
                                drawLine(tickColor, Offset(inset, h - inset), Offset(inset + arm, h - inset), stroke)
                                drawLine(tickColor, Offset(inset, h - inset - arm), Offset(inset, h - inset), stroke)
                                // Bottom-right viewfinder bracket
                                drawLine(tickColor, Offset(w - inset - arm, h - inset), Offset(w - inset, h - inset), stroke)
                                drawLine(tickColor, Offset(w - inset, h - inset - arm), Offset(w - inset, h - inset), stroke)
                            }
                        },
                    contentAlignment = Alignment.Center
                ) {
                    Column(
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(12.dp),
                        modifier = Modifier.padding(20.dp)
                    ) {
                        if (decoderError != null) {
                            Text(
                                text = "DECODER: $decoderError",
                                color = DockDarkColors.Yellow,
                                fontFamily = FontFamily.Monospace,
                                fontWeight = FontWeight.Medium,
                                fontSize = 9.5.sp,
                                letterSpacing = 0.6.sp
                            )
                        }
                        Row(
                            modifier = Modifier
                                .graphicsLayer {
                                    scaleX = startScale
                                    scaleY = startScale
                                }
                                .border(
                                    1.5.dp,
                                    if (state.isLinked) DockDarkColors.LiveGreen else DockDarkColors.Border
                                )
                                .background(
                                    when {
                                        startPressed && state.isLinked -> DisplayStartPressedBg
                                        state.isLinked -> DockDarkColors.LiveSurface
                                        else -> DockDarkColors.Canvas
                                    }
                                )
                                .clickable(
                                    interactionSource = startInteraction,
                                    indication = null,
                                    enabled = state.isLinked
                                ) {
                                    view.performNectAdaConfirmHaptic()
                                    onSetDisplayActive(true)
                                }
                                .padding(horizontal = 22.dp, vertical = 12.dp),
                            horizontalArrangement = Arrangement.spacedBy(9.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            if (state.isLinked) {
                                LiveDiamond(
                                    color = DockDarkColors.LiveGreen,
                                    pulse = true,
                                    size = 8.dp
                                )
                            }
                            Text(
                                text = if (state.isLinked) "START EXTENDED SCREEN" else "AWAITING PC LINK",
                                color = if (state.isLinked) DockDarkColors.LiveGreen else DockDarkColors.InkMuted,
                                fontFamily = FontFamily.Monospace,
                                fontWeight = FontWeight.Bold,
                                fontSize = 11.sp,
                                letterSpacing = 1.2.sp
                            )
                        }
                    }
                }
            }
        }
        return
    }

    // Active full-screen edge-to-edge display mode
    BoxWithConstraints(
        modifier = Modifier
            .fillMaxSize()
            .clipToBounds()
            .background(DockDarkColors.Canvas)
    ) {
        val containerWPx = constraints.maxWidth.toFloat().coerceAtLeast(1f)
        val containerHPx = constraints.maxHeight.toFloat().coerceAtLeast(1f)
        val viewport = remember(containerWPx, containerHPx, disp.width, disp.height, scaleMode) {
            computeVideoViewport(containerWPx, containerHPx, disp.width, disp.height, scaleMode)
        }
        val curViewport by rememberUpdatedState(viewport)
        var trackpadSingleFingerDown by remember { mutableStateOf(false) }

        LaunchedEffect(trackpadSingleFingerDown, touchMode, disp.active) {
            if (!disp.active || touchMode != DisplayTouchMode.TRACKPAD || !trackpadSingleFingerDown) {
                return@LaunchedEffect
            }
            while (true) {
                withFrameNanos { }
                trackpadEngine.onTick(
                    timestampMs = SystemClock.uptimeMillis(),
                    density = density,
                    config = curInputConfig,
                    surfaceWidthPx = containerWPx,
                    surfaceHeightPx = containerHPx
                )
            }
        }

        // Aspect-accurate SurfaceView sized with requiredWidth/requiredHeight so FILL mode is
        // never clamped to container bounds and matches computeVideoViewport 1:1 to the exact pixel!
        val vpWdp = with(LocalDensity.current) { viewport.width.toDp() }
        val vpHdp = with(LocalDensity.current) { viewport.height.toDp() }

        AndroidView(
            modifier = Modifier
                .align(Alignment.Center)
                .requiredWidth(vpWdp)
                .requiredHeight(vpHdp),
            factory = { ctx ->
                SurfaceView(ctx).apply {
                    holder.addCallback(object : SurfaceHolder.Callback {
                        override fun surfaceCreated(holder: SurfaceHolder) {
                            decoder.attachSurface(holder.surface)
                        }

                        override fun surfaceChanged(
                            holder: SurfaceHolder,
                            format: Int,
                            width: Int,
                            height: Int
                        ) {
                            decoder.attachSurface(holder.surface)
                        }

                        override fun surfaceDestroyed(holder: SurfaceHolder) {
                            decoder.detachSurface()
                        }
                    })
                }
            }
        )

        // Touch interaction layer covering the full display canvas (underneath the floating pill)
        Box(
            modifier = Modifier
                .fillMaxSize()
                .pointerInput(Unit) {
                    awaitPointerEventScope {
                        while (true) {
                            val event = awaitPointerEvent(PointerEventPass.Main)
                            val mode = curTouchMode
                            if (mode == DisplayTouchMode.VIEW_ONLY) {
                                continue
                            }
                            val pressed = event.changes.filter { it.pressed }
                            if (pressed.isNotEmpty()) {
                                pressed.forEach { it.consume() }
                                val samples = pressed.map {
                                    TouchSample(it.id.value, it.position.x, it.position.y)
                                }
                                val now = SystemClock.uptimeMillis()
                                if (mode == DisplayTouchMode.TOUCH) {
                                    trackpadSingleFingerDown = false
                                    nativeTouchEngine.onFrame(samples, curViewport)
                                } else {
                                    trackpadSingleFingerDown = (samples.size == 1)
                                    trackpadEngine.onFrame(
                                        pointers = samples,
                                        timestampMs = now,
                                        density = density,
                                        config = curInputConfig,
                                        surfaceWidthPx = containerWPx,
                                        surfaceHeightPx = containerHPx
                                    )
                                }
                            } else if (event.changes.any { !it.pressed && it.previousPressed }) {
                                event.changes.forEach { it.consume() }
                                trackpadSingleFingerDown = false
                                val now = SystemClock.uptimeMillis()
                                if (mode == DisplayTouchMode.TOUCH) {
                                    nativeTouchEngine.onFrame(emptyList(), curViewport)
                                } else {
                                    trackpadEngine.onFrame(
                                        pointers = emptyList(),
                                        timestampMs = now,
                                        density = density,
                                        config = curInputConfig,
                                        surfaceWidthPx = containerWPx,
                                        surfaceHeightPx = containerHPx
                                    )
                                }
                            }
                        }
                    }
                }
        )

        // Tap anywhere outside the expanded floating pill to collapse it immediately without clicking the PC.
        if (pillExpanded || absorbingDismissGesture) {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .pointerInput(Unit) {
                        awaitEachGesture {
                            val down = awaitFirstDown(requireUnconsumed = false)
                            down.consume()
                            absorbingDismissGesture = true
                            pillExpanded = false
                            try {
                                do {
                                    val ev = awaitPointerEvent(PointerEventPass.Main)
                                    ev.changes.forEach { it.consume() }
                                } while (ev.changes.any { it.pressed })
                            } finally {
                                absorbingDismissGesture = false
                            }
                        }
                    }
            )
        }

        // Movable, auto-hiding Floating Edge Pill (freely draggable anywhere on screen, saved in prefs)
        val pillMarginPx = with(LocalDensity.current) { 8.dp.toPx() }
        val pillMaxX = (containerWPx - pillSizePx.width.toFloat() - pillMarginPx * 2f).coerceAtLeast(0f)
        val pillMaxY = (containerHPx - pillSizePx.height.toFloat() - pillMarginPx * 2f).coerceAtLeast(0f)
        val pillOffsetX = (pillMarginPx + pillNormX.coerceIn(0f, 1f) * pillMaxX).roundToInt()
        val pillOffsetY = (pillMarginPx + pillNormY.coerceIn(0f, 1f) * pillMaxY).roundToInt()
        val curPillMaxX by rememberUpdatedState(pillMaxX)
        val curPillMaxY by rememberUpdatedState(pillMaxY)

        if (!pillExpanded) {
            Row(
                modifier = Modifier
                    .align(Alignment.TopStart)
                    .offset { IntOffset(pillOffsetX, pillOffsetY) }
                    .onSizeChanged { pillSizePx = it }
                    .graphicsLayer { alpha = collapsedPillAlpha }
                    .border(
                        1.dp,
                        if (pillDragging) DockDarkColors.LiveGreen else DockDarkColors.LiveBorder
                    )
                    .background(DisplayPillBg)
                    .pointerInput(Unit) {
                        val slopPx = 8f * density
                        awaitEachGesture {
                            val down = awaitFirstDown(requireUnconsumed = false)
                            down.consume()
                            var totalDx = 0f
                            var totalDy = 0f
                            var moved = false
                            while (true) {
                                val event = awaitPointerEvent(PointerEventPass.Main)
                                val change = event.changes.firstOrNull { it.id == down.id } ?: break
                                if (!change.pressed) {
                                    change.consume()
                                    break
                                }
                                val delta = change.position - change.previousPosition
                                change.consume()
                                totalDx += delta.x
                                totalDy += delta.y
                                if (!moved && hypot(totalDx, totalDy) > slopPx) {
                                    moved = true
                                    pillDragging = true
                                }
                                if (moved) {
                                    val mx = curPillMaxX
                                    val my = curPillMaxY
                                    if (mx > 1f) {
                                        pillNormX = (pillNormX + delta.x / mx).coerceIn(0f, 1f)
                                    }
                                    if (my > 1f) {
                                        pillNormY = (pillNormY + delta.y / my).coerceIn(0f, 1f)
                                    }
                                }
                            }
                            if (moved) {
                                pillDragging = false
                                pillInteractionTick++
                                DisplayPillPrefsStore.save(context, pillNormX, pillNormY)
                            } else {
                                view.performNectAdaTapHaptic()
                                pillExpanded = true
                                pillInteractionTick++
                            }
                        }
                    }
                    .padding(horizontal = 8.dp, vertical = 4.dp),
                horizontalArrangement = Arrangement.spacedBy(5.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    text = "⋮⋮",
                    color = DockDarkColors.InkMuted,
                    fontFamily = FontFamily.Monospace,
                    fontSize = 8.sp
                )
                Box(
                    modifier = Modifier
                        .size(5.dp)
                        .background(DockDarkColors.LiveGreen)
                )
                Text(
                    text = "${touchMode.label} · ${disp.rxFps.roundToInt()}FPS",
                    color = DockDarkColors.InkStrong,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.Bold,
                    fontSize = 8.sp,
                    letterSpacing = 0.6.sp,
                    maxLines = 1
                )
            }
        } else {
            Row(
                modifier = Modifier
                    .align(Alignment.TopStart)
                    .offset { IntOffset(pillOffsetX, pillOffsetY) }
                    .onSizeChanged { pillSizePx = it }
                    .border(1.dp, DockDarkColors.LiveGreen)
                    .background(DisplayPillBg)
                    .clickable(
                        interactionSource = remember { MutableInteractionSource() },
                        indication = null
                    ) {
                        pillInteractionTick++
                    }
                    .padding(horizontal = 8.dp, vertical = 5.dp),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                // Dedicated drag handle for moving the expanded toolbar anywhere on screen
                Box(
                    modifier = Modifier
                        .border(
                            1.dp,
                            if (pillDragging) DockDarkColors.LiveGreen else DockDarkColors.Border
                        )
                        .background(DockDarkColors.Canvas)
                        .pointerInput(Unit) {
                            detectDragGestures(
                                onDragStart = {
                                    pillDragging = true
                                    view.performNectAdaTapHaptic()
                                },
                                onDrag = { change, dragAmount ->
                                    change.consume()
                                    val mx = curPillMaxX
                                    val my = curPillMaxY
                                    if (mx > 1f) {
                                        pillNormX = (pillNormX + dragAmount.x / mx).coerceIn(0f, 1f)
                                    }
                                    if (my > 1f) {
                                        pillNormY = (pillNormY + dragAmount.y / my).coerceIn(0f, 1f)
                                    }
                                    pillInteractionTick++
                                },
                                onDragEnd = {
                                    pillDragging = false
                                    DisplayPillPrefsStore.save(context, pillNormX, pillNormY)
                                },
                                onDragCancel = {
                                    pillDragging = false
                                    DisplayPillPrefsStore.save(context, pillNormX, pillNormY)
                                }
                            )
                        }
                        .padding(horizontal = 5.dp, vertical = 2.dp),
                    contentAlignment = Alignment.Center
                ) {
                    Text(
                        text = "⋮⋮",
                        color = if (pillDragging) DockDarkColors.LiveGreen else DockDarkColors.InkPrimary,
                        fontFamily = FontFamily.Monospace,
                        fontWeight = FontWeight.Bold,
                        fontSize = 8.5.sp
                    )
                }

                modeDropdown()

                DisplayPillChip(
                    label = touchMode.label,
                    accent = when (touchMode) {
                        DisplayTouchMode.TOUCH -> DockDarkColors.LiveGreen
                        DisplayTouchMode.TRACKPAD -> DockDarkColors.Cyan
                        DisplayTouchMode.VIEW_ONLY -> DockDarkColors.Yellow
                    },
                    onClick = {
                        view.performNectAdaTapHaptic()
                        nativeTouchEngine.reset()
                        directTouchEngine.reset()
                        trackpadEngine.reset()
                        curOnReleaseAll()
                        touchMode = touchMode.next()
                        pillInteractionTick++
                    }
                )

                DisplayPillChip(
                    label = scaleMode.label,
                    accent = DockDarkColors.InkStrong,
                    onClick = {
                        view.performNectAdaTapHaptic()
                        scaleMode = scaleMode.next()
                        pillInteractionTick++
                    }
                )

                DisplayPillChip(
                    label = "SYNC",
                    accent = DockDarkColors.InkPrimary,
                    onClick = {
                        view.performNectAdaTapHaptic()
                        curOnRequestKeyframe()
                        pillInteractionTick++
                    }
                )

                Text(
                    text = String.format(
                        Locale.US,
                        "%dx%d · %.0fFPS · %.1fM",
                        disp.width,
                        disp.height,
                        disp.rxFps,
                        disp.rxMbps
                    ),
                    color = DockDarkColors.InkPrimary,
                    fontFamily = FontFamily.Monospace,
                    fontSize = 8.5.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )

                DisplayPillChip(
                    label = "STOP",
                    accent = DockDarkColors.Yellow,
                    onClick = {
                        view.performNectAdaConfirmHaptic()
                        pillExpanded = false
                        onSetDisplayActive(false)
                    }
                )

                DisplayPillChip(
                    label = "EXIT",
                    accent = DockDarkColors.InkPrimary,
                    onClick = {
                        view.performNectAdaTapHaptic()
                        onExit()
                    }
                )
            }
        }
    }
}

@Composable
private fun DisplayPillChip(
    label: String,
    accent: Color,
    onClick: () -> Unit
) {
    Box(
        modifier = Modifier
            .border(1.dp, DockDarkColors.Border)
            .background(DockDarkColors.Canvas)
            .clickable(onClick = onClick)
            .padding(horizontal = 7.dp, vertical = 3.dp),
        contentAlignment = Alignment.Center
    ) {
        Text(
            text = label,
            color = accent,
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.Bold,
            fontSize = 8.5.sp,
            letterSpacing = 0.6.sp,
            maxLines = 1
        )
    }
}
