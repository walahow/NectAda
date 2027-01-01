package com.nectada.ui

import android.os.SystemClock
import android.view.HapticFeedbackConstants
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PointMode
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.zIndex
import com.nectada.net.HidButton
import com.nectada.service.LinkUiState
import java.util.Locale
import kotlin.math.abs

private const val HOLD_TO_EDIT_MS = 500L

private object InputOledPalette {
    val Canvas = DockDarkColors.Canvas
    val CardSurface = DockDarkColors.CardSurface
    val Border = DockDarkColors.Border
    val BorderPressed = DockDarkColors.OverflowLine
    val SurfacePressed = DockDarkColors.SurfacePressed
    val InkStrong = DockDarkColors.InkStrong
    val InkPrimary = DockDarkColors.InkPrimary
    val InkMuted = DockDarkColors.InkMuted
    val InkDim = DockDarkColors.InkDim
    val GridDot = Color(0xFF1F1F28)
    val CropMark = DockDarkColors.OverflowLine

    val Cyan = DockDarkColors.Cyan
    val CyanBorder = DockDarkColors.CyanBorder
    val CyanSurface = DockDarkColors.CyanSurface

    val LiveGreen = DockDarkColors.LiveGreen
    val LiveBorder = DockDarkColors.LiveBorder
    val LiveSurface = DockDarkColors.LiveSurface

    val Yellow = DockDarkColors.Yellow
    val YellowBorder = DockDarkColors.YellowBorder
    val YellowSurface = DockDarkColors.YellowSurface

    val Gold = DockDarkColors.Gold
    val GoldBorder = DockDarkColors.GoldBorder
    val GoldSurface = DockDarkColors.GoldSurface
}

@Composable
internal fun InputDockSection(
    state: LinkUiState,
    topBar: @Composable () -> Unit,
    config: InputPadConfig,
    editing: Boolean,
    tuningOpen: Boolean,
    onEnterEditing: () -> Unit,
    onUpdateConfig: (InputPadConfig) -> Unit,
    onResetLayout: () -> Unit,
    onActivity: () -> Unit,
    onHidMouseMove: (Int, Int) -> Unit,
    onHidMouseButton: (HidButton, Boolean) -> Unit,
    onHidMouseWheel: (Int, Int) -> Unit,
    onHidKey: (Int, Boolean, Boolean) -> Unit,
    onHidReleaseAll: () -> Unit
) {
    val view = LocalView.current
    val modifierStates = remember { mutableStateMapOf<ModifierKey, ModifierLatchState>() }

    val curOnMouseMove by rememberUpdatedState(onHidMouseMove)
    val curOnMouseButton by rememberUpdatedState(onHidMouseButton)
    val curOnMouseWheel by rememberUpdatedState(onHidMouseWheel)
    val curOnHidKey by rememberUpdatedState(onHidKey)
    val curOnReleaseAll by rememberUpdatedState(onHidReleaseAll)
    val curOnActivity by rememberUpdatedState(onActivity)
    val curLinked by rememberUpdatedState(state.isLinked)

    val gestureEngine = remember {
        TouchpadGestureEngine(
            object : TouchpadCallbacks {
                override fun onMouseMove(dx: Int, dy: Int) {
                    if (curLinked) curOnMouseMove(dx, dy)
                }

                override fun onMouseButton(button: HidButton, pressed: Boolean) {
                    if (curLinked) curOnMouseButton(button, pressed)
                }

                override fun onMouseWheel(deltaX: Int, deltaY: Int) {
                    if (curLinked) curOnMouseWheel(deltaX, deltaY)
                }

                override fun onHapticTap() {
                    view.performNectAdaTapHaptic()
                }
            }
        )
    }

    fun releaseAllLocalAndRemote() {
        gestureEngine.reset()
        modifierStates.clear()
        curOnReleaseAll()
    }

    DisposableEffect(Unit) {
        onDispose {
            releaseAllLocalAndRemote()
        }
    }

    LaunchedEffect(state.isLinked) {
        if (!state.isLinked) {
            gestureEngine.reset()
            modifierStates.clear()
        }
    }

    LaunchedEffect(editing) {
        if (editing) {
            gestureEngine.reset()
        }
    }

    Column(
        modifier = Modifier.fillMaxSize(),
        verticalArrangement = Arrangement.spacedBy(if (editing) 4.dp else 6.dp)
    ) {
        topBar()

        if (tuningOpen) {
            InputTuningStrip(
                config = config,
                onUpdateConfig = { next ->
                    curOnActivity()
                    onUpdateConfig(next.sanitized())
                }
            )
        }

        if (editing) {
            InputLayoutEditBanner(
                layout = config.layout,
                onToggleOrientation = {
                    curOnActivity()
                    view.performNectAdaTapHaptic()
                    onUpdateConfig(config.copy(layout = config.layout.toggleOrientation()).sanitized())
                },
                onSwap = {
                    curOnActivity()
                    view.performNectAdaTapHaptic()
                    onUpdateConfig(config.copy(layout = config.layout.swapSections()).sanitized())
                },
                onRestoreSection = { id ->
                    curOnActivity()
                    view.performNectAdaTapHaptic()
                    onUpdateConfig(config.copy(layout = config.layout.toggleVisibility(id)).sanitized())
                },
                onReset = {
                    curOnActivity()
                    view.performNectAdaConfirmHaptic()
                    onResetLayout()
                }
            )
        }

        MalleableInputBody(
            state = state,
            config = config,
            editing = editing,
            gestureEngine = gestureEngine,
            modifierStates = modifierStates,
            onModifierStateChange = { mod, st -> modifierStates[mod] = st },
            onEnterEditing = onEnterEditing,
            onUpdateLayout = { nextLayout ->
                curOnActivity()
                onUpdateConfig(config.copy(layout = nextLayout).sanitized())
            },
            onHidMouseButton = { btn, pressed ->
                curOnActivity()
                if (curLinked) curOnMouseButton(btn, pressed)
            },
            onHidKey = { scan, ext, pressed ->
                curOnActivity()
                if (curLinked) curOnHidKey(scan, ext, pressed)
            },
            onActivity = curOnActivity,
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f)
        )
    }
}

@Composable
private fun MalleableInputBody(
    state: LinkUiState,
    config: InputPadConfig,
    editing: Boolean,
    gestureEngine: TouchpadGestureEngine,
    modifierStates: Map<ModifierKey, ModifierLatchState>,
    onModifierStateChange: (ModifierKey, ModifierLatchState) -> Unit,
    onEnterEditing: () -> Unit,
    onUpdateLayout: (InputLayoutConfig) -> Unit,
    onHidMouseButton: (HidButton, Boolean) -> Unit,
    onHidKey: (Int, Boolean, Boolean) -> Unit,
    onActivity: () -> Unit,
    modifier: Modifier = Modifier
) {
    val view = LocalView.current
    val layout = config.layout.sanitized()
    val visible = layout.visibleSections()
    val canHide = visible.size > 1

    val sectionRects = remember { mutableStateMapOf<InputSectionId, Rect>() }
    var draggingId by remember { mutableStateOf<InputSectionId?>(null) }
    var dragOffset by remember { mutableStateOf(Offset.Zero) }
    var dropTargetId by remember { mutableStateOf<InputSectionId?>(null) }
    var bodyWidthPx by remember { mutableIntStateOf(1) }
    var bodyHeightPx by remember { mutableIntStateOf(1) }

    val currentLayout by rememberUpdatedState(layout)
    val currentOnUpdate by rememberUpdatedState(onUpdateLayout)

    @Composable
    fun renderSlot(sectionId: InputSectionId, slotModifier: Modifier) {
        val isDragging = draggingId == sectionId
        val isDropTarget = dropTargetId == sectionId && draggingId != null && draggingId != sectionId

        InputMalleableSlot(
            sectionId = sectionId,
            editing = editing,
            isDragging = isDragging,
            isDropTarget = isDropTarget,
            dragOffset = if (isDragging) dragOffset else Offset.Zero,
            canHide = canHide,
            onHide = {
                view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
                currentOnUpdate(currentLayout.toggleVisibility(sectionId))
            },
            onBoundsChanged = { rect ->
                if (!isDragging) sectionRects[sectionId] = rect
            },
            onDragStart = {
                view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
                draggingId = sectionId
                dragOffset = Offset.Zero
                dropTargetId = null
            },
            onDragDelta = { delta ->
                dragOffset += delta
                val origin = sectionRects[sectionId]
                if (origin != null) {
                    val liveCenter = origin.center + dragOffset
                    val target = sectionRects.entries
                        .firstOrNull { (otherId, rect) ->
                            otherId != sectionId &&
                                otherId !in currentLayout.hiddenSections &&
                                rect.contains(liveCenter)
                        }
                        ?.key
                    if (target != dropTargetId) {
                        dropTargetId = target
                        if (target != null) {
                            view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
                        }
                    }
                }
            },
            onDragFinish = {
                val target = dropTargetId
                if (target != null && target != sectionId) {
                    view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
                    currentOnUpdate(currentLayout.swapSections())
                }
                draggingId = null
                dragOffset = Offset.Zero
                dropTargetId = null
            },
            modifier = slotModifier
        ) {
            when (sectionId) {
                InputSectionId.KEYBOARD -> OledDraftingFrame(
                    modifier = Modifier.fillMaxSize(),
                    backgroundColor = InputOledPalette.Canvas,
                    borderColor = InputOledPalette.Border,
                    overflowColor = DockDarkColors.OverflowLine,
                    longOverflow = 5.dp,
                    shortOverflow = 2.dp
                ) {
                    OledPcKeyboard(
                        enabled = state.isLinked && !editing,
                        modifierHoldOnly = true,
                        modifierStates = modifierStates,
                        onModifierStateChange = onModifierStateChange,
                        onKeyEvent = onHidKey,
                        onActivity = onActivity,
                        modifier = Modifier
                            .fillMaxSize()
                            .padding(4.dp)
                    )
                }

                InputSectionId.TOUCHPAD -> TouchpadTile(
                    enabled = state.isLinked && !editing,
                    config = config,
                    gestureEngine = gestureEngine,
                    onMouseButton = onHidMouseButton,
                    onActivity = onActivity,
                    modifier = Modifier.fillMaxSize()
                )
            }
        }
    }

    Box(
        modifier = modifier
            .padding(5.dp)
            .onSizeChanged {
                bodyWidthPx = it.width.coerceAtLeast(1)
                bodyHeightPx = it.height.coerceAtLeast(1)
            }
    ) {
        if (visible.size == 1) {
            if (editing) {
                renderSlot(visible[0], Modifier.fillMaxSize())
            } else if (layout.splitOrientation == InputSplitOrientation.SIDE_BY_SIDE) {
                Row(modifier = Modifier.fillMaxSize()) {
                    renderSlot(
                        visible[0],
                        Modifier
                            .weight(1f)
                            .fillMaxHeight()
                    )
                    InputHoldDividerVertical(
                        width = 12.dp,
                        onActivity = onActivity,
                        onEnterEditing = onEnterEditing
                    )
                }
            } else {
                Column(modifier = Modifier.fillMaxSize()) {
                    renderSlot(
                        visible[0],
                        Modifier
                            .weight(1f)
                            .fillMaxWidth()
                    )
                    InputHoldDividerHorizontal(
                        height = 12.dp,
                        onActivity = onActivity,
                        onEnterEditing = onEnterEditing
                    )
                }
            }
        } else if (layout.splitOrientation == InputSplitOrientation.SIDE_BY_SIDE) {
            Row(modifier = Modifier.fillMaxSize()) {
                renderSlot(
                    visible[0],
                    Modifier
                        .weight(layout.splitFraction)
                        .fillMaxHeight()
                )
                if (editing) {
                    InputResizeSashVertical(
                        splitFraction = layout.splitFraction,
                        onDragDeltaPx = { dx ->
                            currentOnUpdate(
                                currentLayout.resizeSplit(dx / bodyWidthPx.toFloat())
                            )
                        }
                    )
                } else {
                    InputHoldDividerVertical(
                        width = 14.dp,
                        onActivity = onActivity,
                        onEnterEditing = onEnterEditing
                    )
                }
                renderSlot(
                    visible[1],
                    Modifier
                        .weight(1f - layout.splitFraction)
                        .fillMaxHeight()
                )
            }
        } else {
            Column(modifier = Modifier.fillMaxSize()) {
                renderSlot(
                    visible[0],
                    Modifier
                        .weight(layout.splitFraction)
                        .fillMaxWidth()
                )
                if (editing) {
                    InputResizeSashHorizontal(
                        splitFraction = layout.splitFraction,
                        onDragDeltaPx = { dy ->
                            currentOnUpdate(
                                currentLayout.resizeSplit(dy / bodyHeightPx.toFloat())
                            )
                        }
                    )
                } else {
                    InputHoldDividerHorizontal(
                        height = 14.dp,
                        onActivity = onActivity,
                        onEnterEditing = onEnterEditing
                    )
                }
                renderSlot(
                    visible[1],
                    Modifier
                        .weight(1f - layout.splitFraction)
                        .fillMaxWidth()
                )
            }
        }
    }
}

/**
 * Architectural vertical divider seam between Keyboard and Touchpad (or edge fallback when one
 * section is hidden). Holding steadily for 500ms enters malleable layout edit mode with haptic
 * confirmation and animated gold progress feedback.
 */
@Composable
private fun InputHoldDividerVertical(
    width: Dp,
    onActivity: () -> Unit,
    onEnterEditing: () -> Unit
) {
    val view = LocalView.current
    var holding by remember { mutableStateOf(false) }
    val curOnActivity by rememberUpdatedState(onActivity)
    val curOnEnterEditing by rememberUpdatedState(onEnterEditing)

    val holdProgress = animateFloatAsState(
        targetValue = if (holding) 1f else 0f,
        animationSpec = tween(durationMillis = if (holding) 480 else 110),
        label = "vDividerHoldProgress"
    )

    Box(
        modifier = Modifier
            .width(width)
            .fillMaxHeight()
            .pointerInput(Unit) {
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    down.consume()
                    holding = true
                    val startPos = down.position
                    val slopPx = viewConfiguration.touchSlop * 1.5f
                    val releasedEarly = try {
                        withTimeoutOrNull(HOLD_TO_EDIT_MS) {
                            while (true) {
                                val event = awaitPointerEvent()
                                val change = event.changes.firstOrNull { it.id == down.id }
                                if (change == null || !change.pressed) {
                                    return@withTimeoutOrNull true
                                }
                                if ((change.position - startPos).getDistance() > slopPx) {
                                    return@withTimeoutOrNull true
                                }
                                change.consume()
                            }
                        }
                    } finally {
                        holding = false
                    }
                    if (releasedEarly == null) {
                        curOnActivity()
                        view.performNectAdaConfirmHaptic()
                        curOnEnterEditing()
                        waitForUpOrCancellation()
                    }
                }
            },
        contentAlignment = Alignment.Center
    ) {
        Canvas(modifier = Modifier.fillMaxSize()) {
            val cx = size.width * 0.5f
            val cy = size.height * 0.5f
            val hairlinePx = 1.dp.toPx()
            val p = holdProgress.value

            // Centered subtle 1.dp architectural hairline
            drawLine(
                color = if (p > 0.02f) InputOledPalette.YellowBorder else InputOledPalette.Border,
                start = Offset(cx, 6.dp.toPx()),
                end = Offset(cx, size.height - 6.dp.toPx()),
                strokeWidth = hairlinePx
            )

            // Animated hold-to-edit progress sweep growing outward from the center grip
            if (p > 0.01f) {
                val halfSpan = ((size.height * 0.5f) - 6.dp.toPx()).coerceAtLeast(1f) * p
                drawLine(
                    color = InputOledPalette.Yellow,
                    start = Offset(cx, cy - halfSpan),
                    end = Offset(cx, cy + halfSpan),
                    strokeWidth = 2.dp.toPx()
                )
            }

            // Crisp 3-dot grip mark in OverflowLine (highlights gold/yellow while holding)
            val gripColor = if (p > 0.02f) InputOledPalette.Yellow else DockDarkColors.OverflowLine
            val dotRadius = 1.25.dp.toPx()
            val dotSpacing = 6.dp.toPx()
            drawCircle(gripColor, dotRadius, Offset(cx, cy - dotSpacing))
            drawCircle(gripColor, dotRadius, Offset(cx, cy))
            drawCircle(gripColor, dotRadius, Offset(cx, cy + dotSpacing))
        }
    }
}

/**
 * Architectural horizontal divider seam between stacked sections (or bottom edge fallback).
 * Holding steadily for 500ms enters layout edit mode with haptic and visual confirmation.
 */
@Composable
private fun InputHoldDividerHorizontal(
    height: Dp,
    onActivity: () -> Unit,
    onEnterEditing: () -> Unit
) {
    val view = LocalView.current
    var holding by remember { mutableStateOf(false) }
    val curOnActivity by rememberUpdatedState(onActivity)
    val curOnEnterEditing by rememberUpdatedState(onEnterEditing)

    val holdProgress = animateFloatAsState(
        targetValue = if (holding) 1f else 0f,
        animationSpec = tween(durationMillis = if (holding) 480 else 110),
        label = "hDividerHoldProgress"
    )

    Box(
        modifier = Modifier
            .fillMaxWidth()
            .height(height)
            .pointerInput(Unit) {
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    down.consume()
                    holding = true
                    val startPos = down.position
                    val slopPx = viewConfiguration.touchSlop * 1.5f
                    val releasedEarly = try {
                        withTimeoutOrNull(HOLD_TO_EDIT_MS) {
                            while (true) {
                                val event = awaitPointerEvent()
                                val change = event.changes.firstOrNull { it.id == down.id }
                                if (change == null || !change.pressed) {
                                    return@withTimeoutOrNull true
                                }
                                if ((change.position - startPos).getDistance() > slopPx) {
                                    return@withTimeoutOrNull true
                                }
                                change.consume()
                            }
                        }
                    } finally {
                        holding = false
                    }
                    if (releasedEarly == null) {
                        curOnActivity()
                        view.performNectAdaConfirmHaptic()
                        curOnEnterEditing()
                        waitForUpOrCancellation()
                    }
                }
            },
        contentAlignment = Alignment.Center
    ) {
        Canvas(modifier = Modifier.fillMaxSize()) {
            val cx = size.width * 0.5f
            val cy = size.height * 0.5f
            val hairlinePx = 1.dp.toPx()
            val p = holdProgress.value

            drawLine(
                color = if (p > 0.02f) InputOledPalette.YellowBorder else InputOledPalette.Border,
                start = Offset(6.dp.toPx(), cy),
                end = Offset(size.width - 6.dp.toPx(), cy),
                strokeWidth = hairlinePx
            )

            if (p > 0.01f) {
                val halfSpan = ((size.width * 0.5f) - 6.dp.toPx()).coerceAtLeast(1f) * p
                drawLine(
                    color = InputOledPalette.Yellow,
                    start = Offset(cx - halfSpan, cy),
                    end = Offset(cx + halfSpan, cy),
                    strokeWidth = 2.dp.toPx()
                )
            }

            val gripColor = if (p > 0.02f) InputOledPalette.Yellow else DockDarkColors.OverflowLine
            val dotRadius = 1.25.dp.toPx()
            val dotSpacing = 6.dp.toPx()
            drawCircle(gripColor, dotRadius, Offset(cx - dotSpacing, cy))
            drawCircle(gripColor, dotRadius, Offset(cx, cy))
            drawCircle(gripColor, dotRadius, Offset(cx + dotSpacing, cy))
        }
    }
}

@Composable
private fun TouchpadTile(
    enabled: Boolean,
    config: InputPadConfig,
    gestureEngine: TouchpadGestureEngine,
    onMouseButton: (HidButton, Boolean) -> Unit,
    onActivity: () -> Unit,
    modifier: Modifier = Modifier
) {
    val density = LocalDensity.current.density
    val curConfig by rememberUpdatedState(config)
    val curEnabled by rememberUpdatedState(enabled)
    val curOnActivity by rememberUpdatedState(onActivity)

    var activePoints by remember { mutableStateOf<List<Offset>>(emptyList()) }
    var surfaceSizePx by remember { mutableStateOf(IntSize.Zero) }
    var edgeDir by remember { mutableStateOf(0f to 0f) }

    // VSync-paced Edge-Motion ticker while 1 finger is held down on the touchpad.
    LaunchedEffect(activePoints.size == 1, enabled) {
        if (!enabled || activePoints.size != 1) {
            edgeDir = 0f to 0f
            return@LaunchedEffect
        }
        while (true) {
            withFrameNanos { }
            val sz = surfaceSizePx
            val dir = gestureEngine.onTick(
                timestampMs = SystemClock.uptimeMillis(),
                density = density,
                config = curConfig,
                surfaceWidthPx = sz.width.toFloat(),
                surfaceHeightPx = sz.height.toFloat()
            )
            edgeDir = dir
            if (dir.first != 0f || dir.second != 0f) {
                curOnActivity()
            }
        }
    }

    Column(
        modifier = modifier,
        verticalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        OledDraftingFrame(
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f)
                .onSizeChanged { surfaceSizePx = it }
                .pointerInput(Unit) {
                    awaitPointerEventScope {
                        while (true) {
                            val event = awaitPointerEvent(PointerEventPass.Main)
                            val pressedChanges = event.changes.filter { it.pressed }
                            if (!curEnabled) {
                                if (activePoints.isNotEmpty()) {
                                    activePoints = emptyList()
                                    edgeDir = 0f to 0f
                                    gestureEngine.reset()
                                }
                                continue
                            }
                            val sz = surfaceSizePx
                            if (pressedChanges.isNotEmpty()) {
                                curOnActivity()
                                pressedChanges.forEach { it.consume() }
                                activePoints = pressedChanges.map { it.position }
                                val samples = pressedChanges.map {
                                    TouchSample(it.id.value, it.position.x, it.position.y)
                                }
                                gestureEngine.onFrame(
                                    pointers = samples,
                                    timestampMs = SystemClock.uptimeMillis(),
                                    density = density,
                                    config = curConfig,
                                    surfaceWidthPx = sz.width.toFloat(),
                                    surfaceHeightPx = sz.height.toFloat()
                                )
                            } else if (activePoints.isNotEmpty() || event.changes.any { !it.pressed && it.previousPressed }) {
                                event.changes.forEach { it.consume() }
                                activePoints = emptyList()
                                edgeDir = 0f to 0f
                                gestureEngine.onFrame(
                                    pointers = emptyList(),
                                    timestampMs = SystemClock.uptimeMillis(),
                                    density = density,
                                    config = curConfig,
                                    surfaceWidthPx = sz.width.toFloat(),
                                    surfaceHeightPx = sz.height.toFloat()
                                )
                            }
                        }
                    }
                },
            backgroundColor = InputOledPalette.CardSurface,
            borderColor = if (activePoints.isNotEmpty()) InputOledPalette.CyanBorder else InputOledPalette.Border,
            overflowColor = if (activePoints.isNotEmpty()) InputOledPalette.Cyan else DockDarkColors.OverflowLine,
            longOverflow = 5.dp,
            shortOverflow = 2.dp
        ) {
            // Subtle NectAda Bayer dither corner accent (cached, zero per-frame allocations)
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .bayerDither(
                        dotColor = DockDarkColors.InkMuted,
                        alpha = 0.06f,
                        fade = DitherFade.BOTTOM_RIGHT
                    )
            )

            // Cached architectural micro-dot matrix + registration crop marks (rebuilt only on resize)
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .drawWithCache {
                        val w = size.width
                        val h = size.height
                        val step = 28.dp.toPx().coerceAtLeast(8f)
                        val dotSize = 1.6.dp.toPx()
                        val dots = ArrayList<Offset>()
                        var x = step
                        while (x < w - 10f) {
                            var y = step
                            while (y < h - 10f) {
                                dots.add(Offset(x, y))
                                y += step
                            }
                            x += step
                        }
                        val m = 8.dp.toPx()
                        val len = 10.dp.toPx()
                        val stroke = 1.dp.toPx()

                        onDrawBehind {
                            if (dots.isNotEmpty()) {
                                drawPoints(
                                    points = dots,
                                    pointMode = PointMode.Points,
                                    color = InputOledPalette.GridDot,
                                    strokeWidth = dotSize,
                                    cap = StrokeCap.Square
                                )
                            }
                            drawLine(InputOledPalette.CropMark, Offset(m, m), Offset(m + len, m), stroke)
                            drawLine(InputOledPalette.CropMark, Offset(m, m), Offset(m, m + len), stroke)
                            drawLine(InputOledPalette.CropMark, Offset(w - m, m), Offset(w - m - len, m), stroke)
                            drawLine(InputOledPalette.CropMark, Offset(w - m, m), Offset(w - m, m + len), stroke)
                            drawLine(InputOledPalette.CropMark, Offset(m, h - m), Offset(m + len, h - m), stroke)
                            drawLine(InputOledPalette.CropMark, Offset(m, h - m), Offset(m, h - m - len), stroke)
                            drawLine(InputOledPalette.CropMark, Offset(w - m, h - m), Offset(w - m - len, h - m), stroke)
                            drawLine(InputOledPalette.CropMark, Offset(w - m, h - m), Offset(w - m, h - m - len), stroke)
                        }
                    }
            )

            // Live interactive overlay: 2-stage edge-motion glow + finger tracking reticle
            val reticleStroke = remember(density) { Stroke(width = 1f * density) }
            Canvas(modifier = Modifier.fillMaxSize()) {
                val w = size.width
                val h = size.height

                val (ex, ey) = edgeDir
                val absEx = abs(ex)
                val absEy = abs(ey)
                if (absEx > 0f) {
                    val isStage2 = absEx > 0.5f
                    val color = InputOledPalette.Cyan.copy(alpha = if (isStage2) 0.90f else 0.42f)
                    val edgeStroke = (if (isStage2) 3.dp else 1.5.dp).toPx()
                    val edgeX = if (ex < 0f) 0f else w
                    drawLine(color, Offset(edgeX, 0f), Offset(edgeX, h), edgeStroke)
                }
                if (absEy > 0f) {
                    val isStage2 = absEy > 0.5f
                    val color = InputOledPalette.Cyan.copy(alpha = if (isStage2) 0.90f else 0.42f)
                    val edgeStroke = (if (isStage2) 3.dp else 1.5.dp).toPx()
                    val edgeY = if (ey < 0f) 0f else h
                    drawLine(color, Offset(0f, edgeY), Offset(w, edgeY), edgeStroke)
                }

                if (activePoints.isNotEmpty()) {
                    val reticleColor = InputOledPalette.Cyan.copy(alpha = 0.60f)
                    val strokePx = 1.dp.toPx()
                    val r = 14.dp.toPx()
                    val arm = 8.dp.toPx()
                    for (pt in activePoints) {
                        drawCircle(
                            color = reticleColor,
                            radius = r,
                            center = pt,
                            style = reticleStroke
                        )
                        drawLine(reticleColor, Offset(pt.x - arm, pt.y), Offset(pt.x + arm, pt.y), strokePx)
                        drawLine(reticleColor, Offset(pt.x, pt.y - arm), Offset(pt.x, pt.y + arm), strokePx)
                    }
                }
            }

            // Minimal watermark legend
            Text(
                text = if (!enabled) {
                    "TOUCHPAD STANDBY"
                } else {
                    "1F MOVE/TAP · 2F SCROLL/R-CLICK · 3F MID"
                },
                color = InputOledPalette.InkMuted,
                fontFamily = FontFamily.Monospace,
                fontSize = 8.sp,
                letterSpacing = 0.7.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier
                    .align(Alignment.BottomStart)
                    .padding(horizontal = 10.dp, vertical = 6.dp)
            )
        }

        // Always-on physical L · M · R mouse buttons beneath the full multi-touch gesture surface
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .height(46.dp),
            horizontalArrangement = Arrangement.spacedBy(5.dp)
        ) {
            TouchpadHoldButton(
                label = "LEFT",
                enabled = enabled,
                onStateChange = { down -> onMouseButton(HidButton.LEFT, down) },
                modifier = Modifier
                    .weight(1.35f)
                    .fillMaxHeight()
            )
            TouchpadHoldButton(
                label = "MID",
                enabled = enabled,
                onStateChange = { down -> onMouseButton(HidButton.MIDDLE, down) },
                modifier = Modifier
                    .weight(0.65f)
                    .fillMaxHeight()
            )
            TouchpadHoldButton(
                label = "RIGHT",
                enabled = enabled,
                onStateChange = { down -> onMouseButton(HidButton.RIGHT, down) },
                modifier = Modifier
                    .weight(1.35f)
                    .fillMaxHeight()
            )
        }
    }
}

@Composable
private fun TouchpadHoldButton(
    label: String,
    enabled: Boolean,
    onStateChange: (Boolean) -> Unit,
    modifier: Modifier = Modifier
) {
    val view = LocalView.current
    var pressed by remember { mutableStateOf(false) }
    val curEnabled by rememberUpdatedState(enabled)
    val curOnStateChange by rememberUpdatedState(onStateChange)

    val scale by animateFloatAsState(
        targetValue = if (pressed) 0.96f else 1f,
        animationSpec = tween(durationMillis = 45),
        label = "lmrBtnScale"
    )

    Box(
        modifier = modifier
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
            }
            .border(
                width = if (pressed) 1.5.dp else 1.dp,
                color = if (pressed) InputOledPalette.Cyan else InputOledPalette.Border
            )
            .background(if (pressed) InputOledPalette.CyanSurface else InputOledPalette.CardSurface)
            .pointerInput(Unit) {
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    down.consume()
                    if (!curEnabled) {
                        view.performNectAdaRejectHaptic()
                        waitForUpOrCancellation()
                        return@awaitEachGesture
                    }
                    pressed = true
                    view.performNectAdaTapHaptic()
                    curOnStateChange(true)
                    try {
                        waitForUpOrCancellation()
                    } finally {
                        pressed = false
                        curOnStateChange(false)
                    }
                }
            },
        contentAlignment = Alignment.Center
    ) {
        Text(
            text = label,
            color = when {
                !enabled -> InputOledPalette.InkDim
                pressed -> InputOledPalette.Cyan
                else -> InputOledPalette.InkPrimary
            },
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.Bold,
            fontSize = 9.5.sp,
            letterSpacing = 1.0.sp,
            maxLines = 1
        )
    }
}

@Composable
private fun InputTuningStrip(
    config: InputPadConfig,
    onUpdateConfig: (InputPadConfig) -> Unit
) {
    val view = LocalView.current
    val speedPresets = listOf(0.75f, 1.0f, 1.35f, 1.9f, 2.6f)
    val scrollPresets = listOf(0.7f, 1.0f, 1.5f, 2.0f)

    fun nextPreset(current: Float, presets: List<Float>): Float {
        val next = presets.firstOrNull { it > current + 0.05f }
        return next ?: presets.first()
    }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .border(1.dp, InputOledPalette.GoldBorder)
            .background(InputOledPalette.GoldSurface)
            .horizontalScroll(rememberScrollState())
            .padding(horizontal = 8.dp, vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(
            text = "TUNE:",
            color = InputOledPalette.Gold,
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.Bold,
            fontSize = 8.5.sp,
            letterSpacing = 0.8.sp
        )

        InputChipButton(
            label = "HZ:${config.touchpadHz.label}",
            accent = if (config.touchpadHz != TouchpadHzMode.HZ_60) InputOledPalette.Cyan else InputOledPalette.InkStrong,
            border = if (config.touchpadHz != TouchpadHzMode.HZ_60) InputOledPalette.CyanBorder else InputOledPalette.GoldBorder,
            surface = InputOledPalette.CardSurface,
            onClick = {
                view.performNectAdaTapHaptic()
                onUpdateConfig(config.copy(touchpadHz = config.touchpadHz.next()))
            }
        )
        InputChipButton(
            label = String.format(Locale.US, "SPD %.2fx", config.pointerSpeed),
            accent = InputOledPalette.InkStrong,
            border = InputOledPalette.GoldBorder,
            surface = InputOledPalette.CardSurface,
            onClick = {
                view.performNectAdaTapHaptic()
                onUpdateConfig(config.copy(pointerSpeed = nextPreset(config.pointerSpeed, speedPresets)))
            }
        )
        InputChipButton(
            label = String.format(Locale.US, "SCR %.1fx", config.scrollSpeed),
            accent = InputOledPalette.InkStrong,
            border = InputOledPalette.GoldBorder,
            surface = InputOledPalette.CardSurface,
            onClick = {
                view.performNectAdaTapHaptic()
                onUpdateConfig(config.copy(scrollSpeed = nextPreset(config.scrollSpeed, scrollPresets)))
            }
        )
        InputChipButton(
            label = if (config.naturalScroll) "NAT:ON" else "NAT:OFF",
            accent = if (config.naturalScroll) InputOledPalette.Cyan else InputOledPalette.InkPrimary,
            border = if (config.naturalScroll) InputOledPalette.CyanBorder else InputOledPalette.Border,
            surface = InputOledPalette.CardSurface,
            onClick = {
                view.performNectAdaTapHaptic()
                onUpdateConfig(config.copy(naturalScroll = !config.naturalScroll))
            }
        )
        InputChipButton(
            label = if (config.tapToClick) "TAP:ON" else "TAP:OFF",
            accent = if (config.tapToClick) InputOledPalette.LiveGreen else InputOledPalette.InkPrimary,
            border = if (config.tapToClick) InputOledPalette.LiveBorder else InputOledPalette.Border,
            surface = InputOledPalette.CardSurface,
            onClick = {
                view.performNectAdaTapHaptic()
                onUpdateConfig(config.copy(tapToClick = !config.tapToClick))
            }
        )
        InputChipButton(
            label = if (config.pointerAccel) "ACCEL:ON" else "ACCEL:OFF",
            accent = if (config.pointerAccel) InputOledPalette.LiveGreen else InputOledPalette.InkPrimary,
            border = if (config.pointerAccel) InputOledPalette.LiveBorder else InputOledPalette.Border,
            surface = InputOledPalette.CardSurface,
            onClick = {
                view.performNectAdaTapHaptic()
                onUpdateConfig(config.copy(pointerAccel = !config.pointerAccel))
            }
        )
    }
}

@Composable
private fun InputLayoutEditBanner(
    layout: InputLayoutConfig,
    onToggleOrientation: () -> Unit,
    onSwap: () -> Unit,
    onRestoreSection: (InputSectionId) -> Unit,
    onReset: () -> Unit
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .border(1.dp, InputOledPalette.YellowBorder)
            .background(InputOledPalette.YellowSurface)
            .padding(horizontal = 8.dp, vertical = 4.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically
    ) {
        Row(
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier.weight(1f)
        ) {
            Text(
                text = if (layout.hiddenSections.isEmpty()) {
                    "DRAG TO SWAP · DRAG DIVIDER TO RESIZE"
                } else {
                    "RESTORE:"
                },
                color = InputOledPalette.Yellow,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.Bold,
                fontSize = 8.5.sp,
                letterSpacing = 0.7.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
            layout.hiddenSections.forEach { hidden ->
                Box(
                    modifier = Modifier
                        .border(1.dp, InputOledPalette.YellowBorder)
                        .background(InputOledPalette.CardSurface)
                        .clickable { onRestoreSection(hidden) }
                        .padding(horizontal = 6.dp, vertical = 2.dp)
                ) {
                    Text(
                        text = "+ ${hidden.label}",
                        color = InputOledPalette.InkStrong,
                        fontFamily = FontFamily.Monospace,
                        fontWeight = FontWeight.Bold,
                        fontSize = 8.sp,
                        letterSpacing = 0.6.sp,
                        maxLines = 1
                    )
                }
            }
        }

        Row(horizontalArrangement = Arrangement.spacedBy(5.dp)) {
            if (layout.hiddenSections.isEmpty()) {
                InputChipButton(
                    label = if (layout.splitOrientation == InputSplitOrientation.SIDE_BY_SIDE) "SIDE" else "STACK",
                    accent = InputOledPalette.Yellow,
                    border = InputOledPalette.YellowBorder,
                    surface = InputOledPalette.CardSurface,
                    onClick = onToggleOrientation
                )
                InputChipButton(
                    label = "SWAP",
                    accent = InputOledPalette.InkStrong,
                    border = InputOledPalette.BorderPressed,
                    surface = InputOledPalette.CardSurface,
                    onClick = onSwap
                )
            }
            InputChipButton(
                label = "RESET",
                accent = InputOledPalette.InkPrimary,
                border = InputOledPalette.BorderPressed,
                surface = InputOledPalette.CardSurface,
                onClick = onReset
            )
        }
    }
}

@Composable
private fun InputMalleableSlot(
    sectionId: InputSectionId,
    editing: Boolean,
    isDragging: Boolean,
    isDropTarget: Boolean,
    dragOffset: Offset,
    canHide: Boolean,
    onHide: () -> Unit,
    onBoundsChanged: (Rect) -> Unit,
    onDragStart: () -> Unit,
    onDragDelta: (Offset) -> Unit,
    onDragFinish: () -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit
) {
    val curOnDragStart by rememberUpdatedState(onDragStart)
    val curOnDragDelta by rememberUpdatedState(onDragDelta)
    val curOnDragFinish by rememberUpdatedState(onDragFinish)

    Box(
        modifier = modifier
            .zIndex(if (isDragging) 10f else if (isDropTarget) 2f else 0f)
            .onGloballyPositioned { coords -> onBoundsChanged(coords.boundsInRoot()) }
            .graphicsLayer {
                translationX = dragOffset.x
                translationY = dragOffset.y
                scaleX = if (isDragging) 1.02f else 1f
                scaleY = if (isDragging) 1.02f else 1f
                alpha = if (isDragging) 0.92f else 1f
            }
    ) {
        content()

        if (editing) {
            val frameColor = when {
                isDragging -> InputOledPalette.Gold
                isDropTarget -> InputOledPalette.LiveGreen
                else -> InputOledPalette.Yellow
            }
            val overlayTint = when {
                isDragging -> InputOledPalette.GoldSurface.copy(alpha = 0.45f)
                isDropTarget -> InputOledPalette.LiveSurface.copy(alpha = 0.45f)
                else -> InputOledPalette.Canvas.copy(alpha = 0.36f)
            }
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .background(overlayTint)
                    .border(if (isDragging || isDropTarget) 2.dp else 1.dp, frameColor)
                    .pointerInput(sectionId, editing) {
                        detectDragGestures(
                            onDragStart = { curOnDragStart() },
                            onDrag = { change, dragAmount ->
                                change.consume()
                                curOnDragDelta(dragAmount)
                            },
                            onDragEnd = { curOnDragFinish() },
                            onDragCancel = { curOnDragFinish() }
                        )
                    }
            ) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .align(Alignment.TopCenter)
                        .background(InputOledPalette.Canvas.copy(alpha = 0.88f))
                        .padding(horizontal = 8.dp, vertical = 4.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(
                        text = if (isDropTarget) "⇄ DROP TO SWAP" else "⠿ ${sectionId.label}",
                        color = frameColor,
                        fontFamily = FontFamily.Monospace,
                        fontWeight = FontWeight.Bold,
                        fontSize = 9.sp,
                        letterSpacing = 1.0.sp,
                        maxLines = 1
                    )
                    if (canHide && !isDragging) {
                        Box(
                            modifier = Modifier
                                .border(1.dp, InputOledPalette.BorderPressed)
                                .background(InputOledPalette.CardSurface)
                                .clickable(onClick = onHide)
                                .padding(horizontal = 6.dp, vertical = 1.dp)
                        ) {
                            Text(
                                text = "HIDE",
                                color = InputOledPalette.InkPrimary,
                                fontFamily = FontFamily.Monospace,
                                fontWeight = FontWeight.Bold,
                                fontSize = 8.sp,
                                letterSpacing = 0.8.sp
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun InputResizeSashVertical(
    splitFraction: Float,
    onDragDeltaPx: (Float) -> Unit
) {
    var active by remember { mutableStateOf(false) }
    val curOnDrag by rememberUpdatedState(onDragDeltaPx)
    val pct = (splitFraction * 100f).toInt().coerceIn(1, 99)

    Box(
        modifier = Modifier
            .width(22.dp)
            .fillMaxHeight()
            .pointerInput(Unit) {
                detectHorizontalDragGestures(
                    onDragStart = { active = true },
                    onHorizontalDrag = { change, dragAmount ->
                        change.consume()
                        curOnDrag(dragAmount)
                    },
                    onDragEnd = { active = false },
                    onDragCancel = { active = false }
                )
            },
        contentAlignment = Alignment.Center
    ) {
        Box(
            modifier = Modifier
                .width(1.dp)
                .fillMaxHeight()
                .background(if (active) InputOledPalette.Gold else InputOledPalette.Border)
        )
        Box(
            modifier = Modifier
                .background(InputOledPalette.CardSurface)
                .border(1.dp, if (active) InputOledPalette.Gold else InputOledPalette.Yellow)
                .padding(horizontal = 2.dp, vertical = 8.dp)
        ) {
            Text(
                text = if (active) "$pct" else "┃",
                color = if (active) InputOledPalette.Gold else InputOledPalette.Yellow,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.Bold,
                fontSize = 8.sp
            )
        }
    }
}

@Composable
private fun InputResizeSashHorizontal(
    splitFraction: Float,
    onDragDeltaPx: (Float) -> Unit
) {
    var active by remember { mutableStateOf(false) }
    val curOnDrag by rememberUpdatedState(onDragDeltaPx)
    val pct = (splitFraction * 100f).toInt().coerceIn(1, 99)

    Box(
        modifier = Modifier
            .fillMaxWidth()
            .height(22.dp)
            .pointerInput(Unit) {
                detectVerticalDragGestures(
                    onDragStart = { active = true },
                    onVerticalDrag = { change, dragAmount ->
                        change.consume()
                        curOnDrag(dragAmount)
                    },
                    onDragEnd = { active = false },
                    onDragCancel = { active = false }
                )
            },
        contentAlignment = Alignment.Center
    ) {
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .height(1.dp)
                .background(if (active) InputOledPalette.Gold else InputOledPalette.Border)
        )
        Box(
            modifier = Modifier
                .background(InputOledPalette.CardSurface)
                .border(1.dp, if (active) InputOledPalette.Gold else InputOledPalette.Yellow)
                .padding(horizontal = 10.dp, vertical = 1.dp)
        ) {
            Text(
                text = if (active) "${pct}% / ${100 - pct}%" else "━━━",
                color = if (active) InputOledPalette.Gold else InputOledPalette.Yellow,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.Bold,
                fontSize = 8.sp,
                letterSpacing = 1.0.sp
            )
        }
    }
}

@Composable
private fun InputChipButton(
    label: String,
    accent: Color,
    border: Color,
    surface: Color,
    onClick: () -> Unit
) {
    val interactionSource = remember { MutableInteractionSource() }
    val pressed by interactionSource.collectIsPressedAsState()
    val (pulsing, triggerPulse) = rememberTapPulse(durationMs = 130L)
    val scale by animateFloatAsState(
        targetValue = if (pressed) 0.93f else 1f,
        animationSpec = tween(durationMillis = 50),
        label = "inputChipScale"
    )
    val lit = pressed || pulsing

    Box(
        modifier = Modifier
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
            }
            .border(if (lit) 1.5.dp else 1.dp, if (lit) accent else border)
            .background(if (lit) InputOledPalette.SurfacePressed else surface)
            .clickable(
                interactionSource = interactionSource,
                indication = null,
                onClick = {
                    triggerPulse()
                    onClick()
                }
            )
            .padding(horizontal = 7.dp, vertical = 3.dp),
        contentAlignment = Alignment.Center
    ) {
        Text(
            text = label,
            color = accent,
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.Bold,
            fontSize = 8.5.sp,
            letterSpacing = 0.7.sp,
            maxLines = 1
        )
    }
}
