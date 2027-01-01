package com.nectada.ui

import android.content.Context
import com.nectada.net.HidButton
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.min
import kotlin.math.pow

@Serializable
enum class InputSectionId(val label: String) {
    KEYBOARD("KEYBOARD"),
    TOUCHPAD("TOUCHPAD")
}

@Serializable
enum class InputSplitOrientation(val label: String) {
    SIDE_BY_SIDE("SIDE"),
    STACKED("STACK")
}

@Serializable
enum class TouchpadMode(val label: String) {
    GESTURE("GESTURE"),
    LMR_BUTTONS("L·M·R")
}

@Serializable
enum class TouchpadHzMode(val label: String, val targetHz: Float) {
    HZ_60("60HZ", 60f),
    HZ_90("90HZ", 90f),
    HZ_120("120HZ", 120f),
    MAX("MAX", Float.MAX_VALUE);

    fun next(): TouchpadHzMode = when (this) {
        HZ_60 -> HZ_90
        HZ_90 -> HZ_120
        HZ_120 -> MAX
        MAX -> HZ_60
    }
}

@Serializable
data class InputLayoutConfig(
    val order: List<InputSectionId> = DEFAULT_ORDER,
    val splitOrientation: InputSplitOrientation = InputSplitOrientation.SIDE_BY_SIDE,
    val splitFraction: Float = DEFAULT_SPLIT_FRACTION,
    val hiddenSections: Set<InputSectionId> = emptySet()
) {
    fun visibleSections(): List<InputSectionId> {
        val cleanOrder = normalizeOrder(order)
        return cleanOrder.filter { it !in hiddenSections }.ifEmpty { listOf(cleanOrder.first()) }
    }

    fun sanitized(): InputLayoutConfig {
        val cleanOrder = normalizeOrder(order)
        val cleanSplit = if (splitFraction.isFinite()) {
            splitFraction.coerceIn(MIN_SPLIT_FRACTION, MAX_SPLIT_FRACTION)
        } else {
            DEFAULT_SPLIT_FRACTION
        }
        val cleanHidden = if (hiddenSections.size >= InputSectionId.entries.size) {
            hiddenSections - cleanOrder.first()
        } else {
            hiddenSections
        }
        return copy(
            order = cleanOrder,
            splitFraction = cleanSplit,
            hiddenSections = cleanHidden
        )
    }

    fun swapSections(): InputLayoutConfig {
        val cleanOrder = normalizeOrder(order)
        return copy(order = listOf(cleanOrder[1], cleanOrder[0])).sanitized()
    }

    fun resizeSplit(deltaFraction: Float): InputLayoutConfig {
        if (!deltaFraction.isFinite()) return this
        val current = if (splitFraction.isFinite()) splitFraction else DEFAULT_SPLIT_FRACTION
        return copy(
            splitFraction = (current + deltaFraction)
                .coerceIn(MIN_SPLIT_FRACTION, MAX_SPLIT_FRACTION)
        ).sanitized()
    }

    fun toggleOrientation(): InputLayoutConfig {
        val next = when (splitOrientation) {
            InputSplitOrientation.SIDE_BY_SIDE -> InputSplitOrientation.STACKED
            InputSplitOrientation.STACKED -> InputSplitOrientation.SIDE_BY_SIDE
        }
        return copy(splitOrientation = next).sanitized()
    }

    fun toggleVisibility(id: InputSectionId): InputLayoutConfig {
        val next = if (id in hiddenSections) {
            hiddenSections - id
        } else {
            val visibleCount = InputSectionId.entries.size - hiddenSections.size
            if (visibleCount <= 1) return this
            hiddenSections + id
        }
        return copy(hiddenSections = next).sanitized()
    }

    companion object {
        const val MIN_SPLIT_FRACTION = 0.24f
        const val MAX_SPLIT_FRACTION = 0.76f
        const val DEFAULT_SPLIT_FRACTION = 0.64f

        val DEFAULT_ORDER: List<InputSectionId> = listOf(
            InputSectionId.KEYBOARD,
            InputSectionId.TOUCHPAD
        )

        private fun normalizeOrder(raw: List<InputSectionId>): List<InputSectionId> {
            val out = LinkedHashSet<InputSectionId>(InputSectionId.entries.size)
            raw.forEach { out.add(it) }
            DEFAULT_ORDER.forEach { out.add(it) }
            return out.toList()
        }
    }
}

@Serializable
data class InputPadConfig(
    val layout: InputLayoutConfig = InputLayoutConfig(),
    val touchpadMode: TouchpadMode = TouchpadMode.LMR_BUTTONS,
    val pointerSpeed: Float = DEFAULT_POINTER_SPEED,
    val scrollSpeed: Float = DEFAULT_SCROLL_SPEED,
    val naturalScroll: Boolean = false,
    val tapToClick: Boolean = true,
    val pointerAccel: Boolean = true,
    val imeLiveMode: Boolean = true,
    val touchpadHz: TouchpadHzMode = TouchpadHzMode.HZ_120,
    val modifierHoldOnly: Boolean = true
) {
    fun sanitized(): InputPadConfig {
        val cleanPointerSpeed = if (pointerSpeed.isFinite()) {
            pointerSpeed.coerceIn(MIN_POINTER_SPEED, MAX_POINTER_SPEED)
        } else {
            DEFAULT_POINTER_SPEED
        }
        val cleanScrollSpeed = if (scrollSpeed.isFinite()) {
            scrollSpeed.coerceIn(MIN_SCROLL_SPEED, MAX_SCROLL_SPEED)
        } else {
            DEFAULT_SCROLL_SPEED
        }
        return copy(
            layout = layout.sanitized(),
            touchpadMode = TouchpadMode.LMR_BUTTONS,
            pointerSpeed = cleanPointerSpeed,
            scrollSpeed = cleanScrollSpeed,
            modifierHoldOnly = true
        )
    }

    companion object {
        const val MIN_POINTER_SPEED = 0.5f
        const val MAX_POINTER_SPEED = 3.0f
        const val DEFAULT_POINTER_SPEED = 1.35f
        const val MIN_SCROLL_SPEED = 0.5f
        const val MAX_SCROLL_SPEED = 2.2f
        const val DEFAULT_SCROLL_SPEED = 1.0f
    }
}

object InputPadPrefsStore {
    private const val PREFS_NAME = "nectada_input_pad_prefs"
    private const val KEY_CONFIG_JSON = "input_pad_v1"

    private val json = Json {
        ignoreUnknownKeys = true
        encodeDefaults = true
    }

    fun encode(config: InputPadConfig): String = json.encodeToString(config.sanitized())

    fun decode(raw: String?): InputPadConfig {
        if (raw.isNullOrBlank()) return InputPadConfig()
        return runCatching { json.decodeFromString<InputPadConfig>(raw).sanitized() }
            .getOrElse { InputPadConfig() }
    }

    fun load(context: Context): InputPadConfig {
        val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        return decode(prefs.getString(KEY_CONFIG_JSON, null))
    }

    fun save(context: Context, config: InputPadConfig) {
        val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        prefs.edit().putString(KEY_CONFIG_JSON, encode(config)).apply()
    }

    fun resetLayout(context: Context, current: InputPadConfig): InputPadConfig {
        val updated = current.copy(layout = InputLayoutConfig()).sanitized()
        save(context, updated)
        return updated
    }
}

interface TouchpadCallbacks {
    fun onMouseMove(dx: Int, dy: Int)
    fun onMouseButton(button: HidButton, pressed: Boolean)
    fun onMouseWheel(deltaX: Int, deltaY: Int)
    fun onHapticTap()
}

data class TouchSample(
    val id: Long,
    val xPx: Float,
    val yPx: Float
)

/**
 * Pure-Kotlin multi-touch precision touchpad state machine supporting:
 * - Sub-pixel remainder accumulation and optional speed-adaptive pointer acceleration
 * - 1-finger tap (Left click), double-tap (double click), and tap-and-drag (hold Left while moving)
 * - 2-finger tap (Right click) and 2-finger smooth 2-axis scroll with dominant-axis soft-lock
 * - 3-finger tap (Middle click)
 */
class TouchpadGestureEngine(
    private val callbacks: TouchpadCallbacks
) {
    private var remX = 0f
    private var remY = 0f
    private var scrollRemX = 0f
    private var scrollRemY = 0f

    private var activeGesture = false
    private var gestureStartMs = 0L
    private var lastFrameMs = 0L
    private var maxFingers = 0
    private var maxTravelDp = 0f

    private val prevPointers = LinkedHashMap<Long, TouchSample>()
    private val initialPointers = LinkedHashMap<Long, TouchSample>()
    private val pointerMaxTravelDp = LinkedHashMap<Long, Float>()

    private var lastSingleTapUpMs = -1L
    private var lastSingleTapXDp = 0f
    private var lastSingleTapYDp = 0f
    private var lastSinglePointerXDp = 0f
    private var lastSinglePointerYDp = 0f

    private var tapDragArmed = false
    private var tapDragHolding = false
    private var tapDragAnchor: TouchSample? = null

    // Edge-Motion state: when dragging from the interior into the touchpad edge bezel,
    // keep gliding the cursor smoothly even after the finger hits the physical screen boundary.
    private var startedInInterior = false
    private var lastSinglePxX = 0f
    private var lastSinglePxY = 0f
    private var lastEdgeTickMs = 0L

    fun onFrame(
        pointers: List<TouchSample>,
        timestampMs: Long,
        density: Float,
        config: InputPadConfig,
        surfaceWidthPx: Float = 0f,
        surfaceHeightPx: Float = 0f
    ) {
        val safeDensity = density.coerceAtLeast(0.5f)
        val cleanConfig = config.sanitized()

        if (pointers.isEmpty()) {
            if (!activeGesture) return
            finishGesture(timestampMs, cleanConfig)
            return
        }

        if (!activeGesture) {
            beginGesture(pointers, timestampMs, safeDensity, cleanConfig, surfaceWidthPx, surfaceHeightPx)
            return
        }

        if (pointers.size > maxFingers) {
            maxFingers = pointers.size
        }
        if (pointers.size > 1 && tapDragArmed && !tapDragHolding) {
            tapDragArmed = false
            tapDragAnchor = null
        }

        // Track per-pointer max displacement from initial down position.
        for (p in pointers) {
            val init = initialPointers.getOrPut(p.id) { p }
            val dispDp = hypot(
                (p.xPx - init.xPx) / safeDensity,
                (p.yPx - init.yPx) / safeDensity
            )
            val prevMax = pointerMaxTravelDp[p.id] ?: 0f
            if (dispDp > prevMax) {
                pointerMaxTravelDp[p.id] = dispDp
            }
            if (dispDp > maxTravelDp) {
                maxTravelDp = dispDp
            }
        }

        val dtMs = (timestampMs - lastFrameMs).coerceIn(MIN_DT_MS, MAX_DT_MS)

        if (pointers.size == 1 && maxFingers == 1) {
            val curr = pointers[0]
            lastSinglePxX = curr.xPx
            lastSinglePxY = curr.yPx
            lastSinglePointerXDp = curr.xPx / safeDensity
            lastSinglePointerYDp = curr.yPx / safeDensity

            if (!startedInInterior && isInsideInterior(curr.xPx, curr.yPx, surfaceWidthPx, surfaceHeightPx, safeDensity)) {
                startedInInterior = true
            }

            val elapsedMs = (timestampMs - gestureStartMs).coerceAtLeast(0L)
            if (tapDragArmed && !tapDragHolding) {
                val shouldLatch = maxTravelDp > TAP_DRAG_LATCH_TRAVEL_DP ||
                    elapsedMs > TAP_DRAG_LATCH_HOLD_MS
                if (shouldLatch) {
                    tapDragHolding = true
                    tapDragArmed = false
                    callbacks.onMouseButton(HidButton.LEFT, true)
                    callbacks.onHapticTap()
                    val anchor = tapDragAnchor ?: prevPointers[curr.id]
                    tapDragAnchor = null
                    if (anchor != null) {
                        emitPointerMove(anchor, curr, dtMs, safeDensity, cleanConfig)
                    }
                }
            } else {
                val prev = prevPointers[curr.id]
                if (prev != null) {
                    emitPointerMove(prev, curr, dtMs, safeDensity, cleanConfig)
                }
            }
        } else if (pointers.size == 2 && prevPointers.size == 2) {
            val p0 = pointers[0]
            val p1 = pointers[1]
            val prev0 = prevPointers[p0.id]
            val prev1 = prevPointers[p1.id]
            if (prev0 != null && prev1 != null) {
                val prevCx = (prev0.xPx + prev1.xPx) * 0.5f
                val prevCy = (prev0.yPx + prev1.yPx) * 0.5f
                val currCx = (p0.xPx + p1.xPx) * 0.5f
                val currCy = (p0.yPx + p1.yPx) * 0.5f
                emitTwoFingerScroll(
                    cdxDp = (currCx - prevCx) / safeDensity,
                    cdyDp = (currCy - prevCy) / safeDensity,
                    config = cleanConfig
                )
            }
        }

        prevPointers.clear()
        for (p in pointers) {
            prevPointers[p.id] = p
        }
        lastFrameMs = timestampMs
    }

    /**
     * Periodic tick (~60 Hz while 1 finger is held down) that drives laptop-style Edge-Motion:
     * if the user dragged from the interior into an outer edge zone and holds there (e.g. while
     * highlighting a paragraph or dragging a window), the cursor keeps gliding smoothly in that
     * direction. Returns `(edgeX, edgeY)` in `-1f..1f` for optional UI edge-glow feedback.
     */
    fun onTick(
        timestampMs: Long,
        density: Float,
        config: InputPadConfig,
        surfaceWidthPx: Float,
        surfaceHeightPx: Float
    ): Pair<Float, Float> {
        if (!activeGesture || maxFingers != 1 || prevPointers.size != 1) {
            return 0f to 0f
        }
        if (!startedInInterior || maxTravelDp < EDGE_MOTION_MIN_TRAVEL_DP) {
            lastEdgeTickMs = timestampMs
            return 0f to 0f
        }
        if (surfaceWidthPx <= 1f || surfaceHeightPx <= 1f) {
            lastEdgeTickMs = timestampMs
            return 0f to 0f
        }

        val safeDensity = density.coerceAtLeast(0.5f)
        val cleanConfig = config.sanitized()
        val (edgeX, edgeY) = computeEdgePenetration(
            xPx = lastSinglePxX,
            yPx = lastSinglePxY,
            surfaceWidthPx = surfaceWidthPx,
            surfaceHeightPx = surfaceHeightPx,
            density = safeDensity
        )
        if (edgeX == 0f && edgeY == 0f) {
            lastEdgeTickMs = timestampMs
            return 0f to 0f
        }

        val dtMs = (timestampMs - lastEdgeTickMs).coerceIn(1L, 64L)
        lastEdgeTickMs = timestampMs
        val dtSec = dtMs / 1000f

        fun ease(axis: Float): Float {
            val mag = abs(axis)
            if (mag <= 0f) return 0f
            val baseSpeed = if (mag <= EDGE_STAGE1_SPLIT) {
                // Stage 1 (inner edge band): slow precision glide for fine selection/alignment.
                val t1 = (mag / EDGE_STAGE1_SPLIT).coerceIn(0f, 1f)
                EDGE_STAGE1_MIN_SPEED_PX + (EDGE_STAGE1_MAX_SPEED_PX - EDGE_STAGE1_MIN_SPEED_PX) * t1
            } else {
                // Stage 2 (outer physical edge rim): normal/fast glide speed.
                val t2 = ((mag - EDGE_STAGE1_SPLIT) / (1f - EDGE_STAGE1_SPLIT)).coerceIn(0f, 1f)
                EDGE_STAGE2_MIN_SPEED_PX + (EDGE_STAGE2_MAX_SPEED_PX - EDGE_STAGE2_MIN_SPEED_PX) * (t2 * t2)
            }
            val speedPxPerSec = baseSpeed * cleanConfig.pointerSpeed
            return if (axis > 0f) speedPxPerSec else -speedPxPerSec
        }

        remX += ease(edgeX) * dtSec
        remY += ease(edgeY) * dtSec
        val ix = remX.toInt()
        val iy = remY.toInt()
        if (ix != 0 || iy != 0) {
            remX -= ix
            remY -= iy
            callbacks.onMouseMove(ix, iy)
        }
        return edgeX to edgeY
    }

    fun reset() {
        if (tapDragHolding) {
            tapDragHolding = false
            callbacks.onMouseButton(HidButton.LEFT, false)
        }
        clearGestureState()
        lastSingleTapUpMs = -1L
        lastSingleTapXDp = 0f
        lastSingleTapYDp = 0f
    }

    private fun beginGesture(
        pointers: List<TouchSample>,
        timestampMs: Long,
        safeDensity: Float,
        config: InputPadConfig,
        surfaceWidthPx: Float,
        surfaceHeightPx: Float
    ) {
        activeGesture = true
        gestureStartMs = timestampMs
        lastFrameMs = timestampMs
        lastEdgeTickMs = timestampMs
        maxFingers = pointers.size
        maxTravelDp = 0f
        remX = 0f
        remY = 0f
        scrollRemX = 0f
        scrollRemY = 0f
        startedInInterior = false
        prevPointers.clear()
        initialPointers.clear()
        pointerMaxTravelDp.clear()

        for (p in pointers) {
            prevPointers[p.id] = p
            initialPointers[p.id] = p
            pointerMaxTravelDp[p.id] = 0f
        }

        tapDragArmed = false
        tapDragAnchor = null

        if (pointers.size == 1) {
            val p = pointers[0]
            lastSinglePxX = p.xPx
            lastSinglePxY = p.yPx
            val xDp = p.xPx / safeDensity
            val yDp = p.yPx / safeDensity
            lastSinglePointerXDp = xDp
            lastSinglePointerYDp = yDp
            startedInInterior = isInsideInterior(
                p.xPx,
                p.yPx,
                surfaceWidthPx,
                surfaceHeightPx,
                safeDensity
            )

            if (config.tapToClick && lastSingleTapUpMs >= 0L) {
                val sinceTapMs = timestampMs - lastSingleTapUpMs
                val distFromTapDp = hypot(xDp - lastSingleTapXDp, yDp - lastSingleTapYDp)
                if (sinceTapMs in 0L..TAP_DRAG_WINDOW_MS && distFromTapDp <= TAP_DRAG_MAX_DIST_DP) {
                    tapDragArmed = true
                    tapDragAnchor = p
                }
            }
        }
    }

    private fun finishGesture(timestampMs: Long, config: InputPadConfig) {
        val durationMs = (timestampMs - gestureStartMs).coerceAtLeast(0L)
        val gestureMaxFingers = maxFingers
        val gestureMaxTravel = maxTravelDp
        val avgTravelDp = if (pointerMaxTravelDp.isEmpty()) {
            0f
        } else {
            pointerMaxTravelDp.values.sum() / pointerMaxTravelDp.size.toFloat()
        }
        val wasHoldingDrag = tapDragHolding
        val endX = lastSinglePointerXDp
        val endY = lastSinglePointerYDp

        clearGestureState()

        if (wasHoldingDrag) {
            tapDragHolding = false
            lastSingleTapUpMs = -1L
            callbacks.onMouseButton(HidButton.LEFT, false)
            return
        }

        if (!config.tapToClick) {
            lastSingleTapUpMs = -1L
            return
        }

        when (gestureMaxFingers) {
            1 -> {
                if (durationMs <= TAP_1F_MAX_MS && gestureMaxTravel <= TAP_1F_MAX_TRAVEL_DP) {
                    callbacks.onMouseButton(HidButton.LEFT, true)
                    callbacks.onMouseButton(HidButton.LEFT, false)
                    callbacks.onHapticTap()
                    lastSingleTapUpMs = timestampMs
                    lastSingleTapXDp = endX
                    lastSingleTapYDp = endY
                } else {
                    lastSingleTapUpMs = -1L
                }
            }
            2 -> {
                lastSingleTapUpMs = -1L
                if (durationMs <= TAP_2F_MAX_MS && avgTravelDp <= TAP_2F_MAX_TRAVEL_DP) {
                    callbacks.onMouseButton(HidButton.RIGHT, true)
                    callbacks.onMouseButton(HidButton.RIGHT, false)
                    callbacks.onHapticTap()
                }
            }
            3 -> {
                lastSingleTapUpMs = -1L
                if (durationMs <= TAP_3F_MAX_MS && avgTravelDp <= TAP_3F_MAX_TRAVEL_DP) {
                    callbacks.onMouseButton(HidButton.MIDDLE, true)
                    callbacks.onMouseButton(HidButton.MIDDLE, false)
                    callbacks.onHapticTap()
                }
            }
            else -> {
                lastSingleTapUpMs = -1L
            }
        }
    }

    private fun emitPointerMove(
        from: TouchSample,
        to: TouchSample,
        dtMs: Long,
        safeDensity: Float,
        config: InputPadConfig
    ) {
        val dxDp = (to.xPx - from.xPx) / safeDensity
        val dyDp = (to.yPx - from.yPx) / safeDensity
        if (dxDp == 0f && dyDp == 0f) return

        val distDp = hypot(dxDp, dyDp)
        val speedDpPerSec = distDp * 1000f / dtMs.toFloat()
        val accel = if (config.pointerAccel) {
            1.0f + min(MAX_ACCEL_BONUS, (speedDpPerSec / ACCEL_REF_DP_PER_SEC).pow(ACCEL_EXPONENT))
        } else {
            1.0f
        }
        val gain = config.pointerSpeed * accel * POINTER_BASE_GAIN
        remX += dxDp * gain
        remY += dyDp * gain

        val ix = remX.toInt()
        val iy = remY.toInt()
        if (ix != 0 || iy != 0) {
            remX -= ix
            remY -= iy
            callbacks.onMouseMove(ix, iy)
        }
    }

    private fun emitTwoFingerScroll(
        cdxDp: Float,
        cdyDp: Float,
        config: InputPadConfig
    ) {
        var dx = cdxDp
        var dy = cdyDp
        val absX = abs(dx)
        val absY = abs(dy)
        if (absY > absX * DOMINANT_AXIS_RATIO) {
            dx = 0f
        } else if (absX > absY * DOMINANT_AXIS_RATIO) {
            dy = 0f
        }
        if (dx == 0f && dy == 0f) return

        // Standard Windows: fingers down (+dy) scrolls down (-deltaY), fingers right (+dx) scrolls right (+deltaX).
        // Natural: fingers down (+dy) scrolls up (+deltaY), fingers right (+dx) scrolls left (-deltaX).
        val verticalSign = if (config.naturalScroll) 1f else -1f
        val horizontalSign = if (config.naturalScroll) -1f else 1f
        val scale = config.scrollSpeed * SCROLL_BASE_GAIN

        scrollRemX += dx * horizontalSign * scale
        scrollRemY += dy * verticalSign * scale

        val wx = scrollRemX.toInt()
        val wy = scrollRemY.toInt()
        if (wx != 0 || wy != 0) {
            scrollRemX -= wx
            scrollRemY -= wy
            callbacks.onMouseWheel(wx, wy)
        }
    }

    private fun clearGestureState() {
        activeGesture = false
        gestureStartMs = 0L
        lastFrameMs = 0L
        lastEdgeTickMs = 0L
        maxFingers = 0
        maxTravelDp = 0f
        remX = 0f
        remY = 0f
        scrollRemX = 0f
        scrollRemY = 0f
        startedInInterior = false
        lastSinglePxX = 0f
        lastSinglePxY = 0f
        tapDragArmed = false
        tapDragAnchor = null
        prevPointers.clear()
        initialPointers.clear()
        pointerMaxTravelDp.clear()
    }

    private fun edgeMarginPx(surfaceWidthPx: Float, surfaceHeightPx: Float, density: Float): Pair<Float, Float> {
        val base = EDGE_MOTION_MARGIN_DP * density
        val mx = min(base, surfaceWidthPx * EDGE_MOTION_MAX_FRACTION)
        val my = min(base, surfaceHeightPx * EDGE_MOTION_MAX_FRACTION)
        return mx to my
    }

    private fun isInsideInterior(
        xPx: Float,
        yPx: Float,
        surfaceWidthPx: Float,
        surfaceHeightPx: Float,
        density: Float
    ): Boolean {
        if (surfaceWidthPx <= 1f || surfaceHeightPx <= 1f) return false
        val (mx, my) = edgeMarginPx(surfaceWidthPx, surfaceHeightPx, density)
        return xPx > mx && xPx < (surfaceWidthPx - mx) && yPx > my && yPx < (surfaceHeightPx - my)
    }

    private fun computeEdgePenetration(
        xPx: Float,
        yPx: Float,
        surfaceWidthPx: Float,
        surfaceHeightPx: Float,
        density: Float
    ): Pair<Float, Float> {
        val (mx, my) = edgeMarginPx(surfaceWidthPx, surfaceHeightPx, density)
        if (mx <= 0.5f || my <= 0.5f) return 0f to 0f
        val left = ((mx - xPx) / mx).coerceIn(0f, 1f)
        val right = ((xPx - (surfaceWidthPx - mx)) / mx).coerceIn(0f, 1f)
        val top = ((my - yPx) / my).coerceIn(0f, 1f)
        val bottom = ((yPx - (surfaceHeightPx - my)) / my).coerceIn(0f, 1f)
        return (right - left) to (bottom - top)
    }

    companion object {
        private const val MIN_DT_MS = 4L
        private const val MAX_DT_MS = 80L

        private const val POINTER_BASE_GAIN = 1.45f
        private const val ACCEL_REF_DP_PER_SEC = 900f
        private const val ACCEL_EXPONENT = 1.25f
        private const val MAX_ACCEL_BONUS = 1.8f

        private const val EDGE_MOTION_MARGIN_DP = 18f
        private const val EDGE_MOTION_MAX_FRACTION = 0.18f
        private const val EDGE_MOTION_MIN_TRAVEL_DP = 10f
        private const val EDGE_STAGE1_SPLIT = 0.5f
        private const val EDGE_STAGE1_MIN_SPEED_PX = 95f
        private const val EDGE_STAGE1_MAX_SPEED_PX = 175f
        private const val EDGE_STAGE2_MIN_SPEED_PX = 280f
        private const val EDGE_STAGE2_MAX_SPEED_PX = 760f

        private const val SCROLL_BASE_GAIN = 3.2f
        private const val DOMINANT_AXIS_RATIO = 1.8f

        private const val TAP_1F_MAX_MS = 190L
        private const val TAP_1F_MAX_TRAVEL_DP = 10f
        private const val TAP_2F_MAX_MS = 220L
        private const val TAP_2F_MAX_TRAVEL_DP = 14f
        private const val TAP_3F_MAX_MS = 240L
        private const val TAP_3F_MAX_TRAVEL_DP = 16f

        private const val TAP_DRAG_WINDOW_MS = 230L
        private const val TAP_DRAG_MAX_DIST_DP = 28f
        private const val TAP_DRAG_LATCH_TRAVEL_DP = 4f
        private const val TAP_DRAG_LATCH_HOLD_MS = 140L
    }
}

const val IME_SENTINEL = "\u200B"

data class ImeTextDiff(
    val backspaces: Int,
    val insertText: String
)

/**
 * Computes the minimal backspace count and suffix insertion needed to transform [previous] into
 * [current] for live Android IME streaming. Strips a leading [IME_SENTINEL] if present; if the
 * sentinel itself was deleted on an otherwise empty field, emits a single backspace.
 */
fun computeImeTextDiff(previous: String, current: String): ImeTextDiff {
    val prevHasSentinel = previous.startsWith(IME_SENTINEL)
    val currHasSentinel = current.startsWith(IME_SENTINEL)
    val oldBody = if (prevHasSentinel) previous.substring(IME_SENTINEL.length) else previous
    val newBody = if (currHasSentinel) current.substring(IME_SENTINEL.length) else current

    if (prevHasSentinel && !currHasSentinel && oldBody.isEmpty() && newBody.isEmpty()) {
        return ImeTextDiff(backspaces = 1, insertText = "")
    }

    val minLen = minOf(oldBody.length, newBody.length)
    var lcp = 0
    while (lcp < minLen && oldBody[lcp] == newBody[lcp]) {
        lcp++
    }
    return ImeTextDiff(
        backspaces = oldBody.length - lcp,
        insertText = newBody.substring(lcp)
    )
}
