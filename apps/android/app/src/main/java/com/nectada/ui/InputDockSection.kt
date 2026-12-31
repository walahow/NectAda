package com.nectada.ui

import android.app.Activity
import android.content.Context
import android.graphics.Typeface
import android.os.SystemClock
import android.text.Editable
import android.text.InputType
import android.text.TextWatcher
import android.util.TypedValue
import android.view.HapticFeedbackConstants
import android.view.KeyEvent
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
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
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.zIndex
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import com.nectada.net.HidButton
import com.nectada.service.LinkUiState
import kotlinx.coroutines.delay
import java.util.Locale

private object InputOledPalette {
    val Canvas = Color(0xFF000000)
    val Border = Color(0xFF222228)
    val BorderPressed = Color(0xFF52525B)
    val SurfacePressed = Color(0xFF141418)
    val InkStrong = Color(0xFFD4D4D8)
    val InkPrimary = Color(0xFFA1A1AA)
    val InkMuted = Color(0xFF52525B)
    val InkDim = Color(0xFF3A3A44)
    val GridDot = Color(0xFF14141A)
    val CropMark = Color(0xFF2E2E38)

    val Cyan = Color(0xFF49ADC9)
    val CyanBorder = Color(0xFF1F4B58)
    val CyanSurface = Color(0xFF061317)

    val LiveGreen = Color(0xFF239E3B)
    val LiveBorder = Color(0xFF1A4D26)
    val LiveSurface = Color(0xFF07140A)

    val Amber = Color(0xFFD97706)
    val AmberBorder = Color(0xFF5A370D)
    val AmberSurface = Color(0xFF140D04)

    val Gold = Color(0xFFC9B269)
    val GoldBorder = Color(0xFF5A4E27)
    val GoldSurface = Color(0xFF141106)
}

@Composable
internal fun InputDockSection(
    state: LinkUiState,
    topBar: @Composable () -> Unit,
    config: InputPadConfig,
    editing: Boolean,
    imeOpen: Boolean,
    tuningOpen: Boolean,
    onUpdateConfig: (InputPadConfig) -> Unit,
    onResetLayout: () -> Unit,
    onToggleIme: (Boolean) -> Unit,
    onToggleTuning: () -> Unit,
    onActivity: () -> Unit,
    onHidMouseMove: (Int, Int) -> Unit,
    onHidMouseButton: (HidButton, Boolean) -> Unit,
    onHidMouseWheel: (Int, Int) -> Unit,
    onHidKey: (Int, Boolean, Boolean) -> Unit,
    onHidReleaseAll: () -> Unit,
    onInputText: (String) -> Unit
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

    LaunchedEffect(editing, imeOpen) {
        if (editing || imeOpen) {
            gestureEngine.reset()
        }
    }

    val activeModifiers = ModifierKey.entries.filter {
        (modifierStates[it] ?: ModifierLatchState.OFF) != ModifierLatchState.OFF
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .then(if (imeOpen) Modifier.imePadding() else Modifier),
        verticalArrangement = Arrangement.spacedBy(if (editing) 4.dp else 6.dp)
    ) {
        topBar()

        // Sub-header: mode badge, active modifiers, GESTURE/L·M·R switch, IME toggle, TUNE toggle
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .border(1.dp, InputOledPalette.Border)
                .background(InputOledPalette.Canvas)
                .padding(horizontal = 8.dp, vertical = 4.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Row(
                modifier = Modifier.weight(1f),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    text = "// KB_TOUCHPAD",
                    color = InputOledPalette.Cyan,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.Bold,
                    fontSize = 9.5.sp,
                    letterSpacing = 1.0.sp,
                    maxLines = 1
                )

                if (activeModifiers.isNotEmpty()) {
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        modifier = Modifier.clickable {
                            curOnActivity()
                            view.performNectAdaTapHaptic()
                            releaseAllLocalAndRemote()
                        }
                    ) {
                        for (mod in activeModifiers) {
                            val st = modifierStates[mod] ?: ModifierLatchState.OFF
                            val accent = if (st == ModifierLatchState.LOCKED) {
                                InputOledPalette.LiveGreen
                            } else {
                                InputOledPalette.Amber
                            }
                            Text(
                                text = if (st == ModifierLatchState.LOCKED) "[${mod.label}*]" else "[${mod.label}]",
                                color = accent,
                                fontFamily = FontFamily.Monospace,
                                fontWeight = FontWeight.Bold,
                                fontSize = 8.5.sp,
                                maxLines = 1
                            )
                        }
                    }
                } else {
                    Text(
                        text = when {
                            !state.isLinked -> "DISCONNECTED"
                            imeOpen -> "GBOARD IME"
                            else -> "${config.touchpadMode.label} · ${String.format(Locale.US, "%.1fx", config.pointerSpeed)} · ${config.touchpadHz.label}"
                        },
                        color = if (state.isLinked) InputOledPalette.InkMuted else InputOledPalette.Amber,
                        fontFamily = FontFamily.Monospace,
                        fontSize = 8.5.sp,
                        letterSpacing = 0.6.sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
            }

            Row(horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                if (!imeOpen) {
                    val isHold = config.modifierHoldOnly
                    InputChipButton(
                        label = if (isHold) "MOD:HOLD" else "MOD:TOG",
                        accent = if (isHold) InputOledPalette.LiveGreen else InputOledPalette.Amber,
                        border = if (isHold) InputOledPalette.LiveBorder else InputOledPalette.AmberBorder,
                        surface = if (isHold) InputOledPalette.LiveSurface else InputOledPalette.AmberSurface,
                        onClick = {
                            curOnActivity()
                            view.performNectAdaTapHaptic()
                            releaseAllLocalAndRemote()
                            onUpdateConfig(config.copy(modifierHoldOnly = !isHold))
                        }
                    )

                    val isLmr = config.touchpadMode == TouchpadMode.LMR_BUTTONS
                    InputChipButton(
                        label = config.touchpadMode.label,
                        accent = if (isLmr) InputOledPalette.Cyan else InputOledPalette.InkStrong,
                        border = if (isLmr) InputOledPalette.CyanBorder else InputOledPalette.Border,
                        surface = if (isLmr) InputOledPalette.CyanSurface else InputOledPalette.Canvas,
                        onClick = {
                            curOnActivity()
                            view.performNectAdaTapHaptic()
                            val nextMode = if (isLmr) TouchpadMode.GESTURE else TouchpadMode.LMR_BUTTONS
                            onUpdateConfig(config.copy(touchpadMode = nextMode))
                        }
                    )
                }

                InputChipButton(
                    label = if (imeOpen) "IME:ON" else "IME",
                    accent = if (imeOpen) InputOledPalette.LiveGreen else InputOledPalette.InkStrong,
                    border = if (imeOpen) InputOledPalette.LiveBorder else InputOledPalette.Border,
                    surface = if (imeOpen) InputOledPalette.LiveSurface else InputOledPalette.Canvas,
                    onClick = {
                        curOnActivity()
                        view.performNectAdaTapHaptic()
                        onToggleIme(!imeOpen)
                    }
                )

                if (!imeOpen) {
                    InputChipButton(
                        label = if (tuningOpen) "TUNE*" else "TUNE",
                        accent = if (tuningOpen) InputOledPalette.Gold else InputOledPalette.InkPrimary,
                        border = if (tuningOpen) InputOledPalette.GoldBorder else InputOledPalette.Border,
                        surface = if (tuningOpen) InputOledPalette.GoldSurface else InputOledPalette.Canvas,
                        onClick = {
                            curOnActivity()
                            view.performNectAdaTapHaptic()
                            onToggleTuning()
                        }
                    )
                }
            }
        }

        if (tuningOpen && !imeOpen) {
            InputTuningStrip(
                config = config,
                onUpdateConfig = { next ->
                    curOnActivity()
                    onUpdateConfig(next)
                }
            )
        }

        if (editing && !imeOpen) {
            InputLayoutEditBanner(
                layout = config.layout,
                onToggleOrientation = {
                    curOnActivity()
                    view.performNectAdaTapHaptic()
                    onUpdateConfig(config.copy(layout = config.layout.toggleOrientation()))
                },
                onSwap = {
                    curOnActivity()
                    view.performNectAdaTapHaptic()
                    onUpdateConfig(config.copy(layout = config.layout.swapSections()))
                },
                onRestoreSection = { id ->
                    curOnActivity()
                    view.performNectAdaTapHaptic()
                    onUpdateConfig(config.copy(layout = config.layout.toggleVisibility(id)))
                },
                onReset = {
                    curOnActivity()
                    view.performNectAdaConfirmHaptic()
                    onResetLayout()
                }
            )
        }

        if (imeOpen) {
            ImeQuickTypePanel(
                enabled = state.isLinked,
                liveMode = config.imeLiveMode,
                modifierStates = modifierStates,
                onModifierStateChange = { mod, st ->
                    modifierStates[mod] = st
                },
                onToggleLiveMode = {
                    curOnActivity()
                    view.performNectAdaTapHaptic()
                    onUpdateConfig(config.copy(imeLiveMode = !config.imeLiveMode))
                },
                onHidKey = { scan, ext, pressed ->
                    curOnActivity()
                    if (curLinked) curOnHidKey(scan, ext, pressed)
                },
                onInputText = { text ->
                    curOnActivity()
                    if (curLinked && text.isNotEmpty()) onInputText(text)
                },
                onClose = {
                    curOnActivity()
                    view.performNectAdaTapHaptic()
                    onToggleIme(false)
                },
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f)
            )
        } else {
            MalleableInputBody(
                state = state,
                config = config,
                editing = editing,
                gestureEngine = gestureEngine,
                modifierStates = modifierStates,
                onModifierStateChange = { mod, st -> modifierStates[mod] = st },
                onUpdateLayout = { nextLayout ->
                    curOnActivity()
                    onUpdateConfig(config.copy(layout = nextLayout))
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
}

@Composable
private fun MalleableInputBody(
    state: LinkUiState,
    config: InputPadConfig,
    editing: Boolean,
    gestureEngine: TouchpadGestureEngine,
    modifierStates: Map<ModifierKey, ModifierLatchState>,
    onModifierStateChange: (ModifierKey, ModifierLatchState) -> Unit,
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
                InputSectionId.KEYBOARD -> OledPcKeyboard(
                    enabled = state.isLinked && !editing,
                    modifierHoldOnly = config.modifierHoldOnly,
                    modifierStates = modifierStates,
                    onModifierStateChange = onModifierStateChange,
                    onKeyEvent = onHidKey,
                    onActivity = onActivity,
                    modifier = Modifier.fillMaxSize()
                )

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
        modifier = modifier.onSizeChanged {
            bodyWidthPx = it.width.coerceAtLeast(1)
            bodyHeightPx = it.height.coerceAtLeast(1)
        }
    ) {
        if (visible.size == 1) {
            renderSlot(visible[0], Modifier.fillMaxSize())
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
                    Spacer(modifier = Modifier.width(6.dp))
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
                    Spacer(modifier = Modifier.height(6.dp))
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

    // VSync-paced Edge-Motion ticker (60/90/120/MAX Hz) while 1 finger is held down on the touchpad.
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
        verticalArrangement = Arrangement.spacedBy(5.dp)
    ) {
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f)
                .onSizeChanged { surfaceSizePx = it }
                .border(
                    width = if (activePoints.isNotEmpty()) 1.5.dp else 1.dp,
                    color = if (activePoints.isNotEmpty()) InputOledPalette.CyanBorder else InputOledPalette.Border
                )
                .background(InputOledPalette.Canvas)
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
                }
        ) {
            // Burn-in safe architectural OLED tracking canvas
            Canvas(modifier = Modifier.fillMaxSize()) {
                val w = size.width
                val h = size.height

                // Whisper-dim micro-dot reference grid
                val step = 28.dp.toPx()
                val dotRadius = 0.85.dp.toPx()
                var x = step
                while (x < w - 10f) {
                    var y = step
                    while (y < h - 10f) {
                        drawCircle(
                            color = InputOledPalette.GridDot,
                            radius = dotRadius,
                            center = Offset(x, y)
                        )
                        y += step
                    }
                    x += step
                }

                // Subtle corner registration crop marks
                val m = 8.dp.toPx()
                val len = 10.dp.toPx()
                val stroke = 1.dp.toPx()
                drawLine(InputOledPalette.CropMark, Offset(m, m), Offset(m + len, m), stroke)
                drawLine(InputOledPalette.CropMark, Offset(m, m), Offset(m, m + len), stroke)
                drawLine(InputOledPalette.CropMark, Offset(w - m, m), Offset(w - m - len, m), stroke)
                drawLine(InputOledPalette.CropMark, Offset(w - m, m), Offset(w - m, m + len), stroke)
                drawLine(InputOledPalette.CropMark, Offset(m, h - m), Offset(m + len, h - m), stroke)
                drawLine(InputOledPalette.CropMark, Offset(m, h - m), Offset(m, h - m - len), stroke)
                drawLine(InputOledPalette.CropMark, Offset(w - m, h - m), Offset(w - m - len, h - m), stroke)
                drawLine(InputOledPalette.CropMark, Offset(w - m, h - m), Offset(w - m, h - m - len), stroke)

                // 2-stage Edge-Motion visual cue: subtle Stage 1 (slow) vs bright Stage 2 (normal/fast)
                val (ex, ey) = edgeDir
                val absEx = kotlin.math.abs(ex)
                val absEy = kotlin.math.abs(ey)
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

                // Live tracking crosshair reticle under active finger(s)
                val reticleColor = InputOledPalette.Cyan.copy(alpha = 0.55f)
                val r = 14.dp.toPx()
                val arm = 8.dp.toPx()
                for (pt in activePoints) {
                    drawCircle(
                        color = reticleColor,
                        radius = r,
                        center = pt,
                        style = androidx.compose.ui.graphics.drawscope.Stroke(width = 1.dp.toPx())
                    )
                    drawLine(reticleColor, Offset(pt.x - arm, pt.y), Offset(pt.x + arm, pt.y), 1.dp.toPx())
                    drawLine(reticleColor, Offset(pt.x, pt.y - arm), Offset(pt.x, pt.y + arm), 1.dp.toPx())
                }
            }

            // Minimal watermark legend
            Text(
                text = if (!enabled) {
                    "TOUCHPAD STANDBY"
                } else if (config.touchpadMode == TouchpadMode.LMR_BUTTONS) {
                    "TRACKPAD · 2F SCROLL · L/M/R BELOW"
                } else {
                    "1F MOVE/TAP · 2F R-CLICK/SCROLL · 3F MID"
                },
                color = InputOledPalette.InkDim,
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

        if (config.touchpadMode == TouchpadMode.LMR_BUTTONS) {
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
            .background(if (pressed) InputOledPalette.CyanSurface else InputOledPalette.Canvas)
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
                !enabled -> InputOledPalette.InkMuted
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
private fun ImeQuickTypePanel(
    enabled: Boolean,
    liveMode: Boolean,
    modifierStates: Map<ModifierKey, ModifierLatchState>,
    onModifierStateChange: (ModifierKey, ModifierLatchState) -> Unit,
    onToggleLiveMode: () -> Unit,
    onHidKey: (Int, Boolean, Boolean) -> Unit,
    onInputText: (String) -> Unit,
    onClose: () -> Unit,
    modifier: Modifier = Modifier
) {
    val context = LocalContext.current
    val view = LocalView.current
    val activity = context as? Activity
    val curLiveMode by rememberUpdatedState(liveMode)
    val curEnabled by rememberUpdatedState(enabled)
    val curOnHidKey by rememberUpdatedState(onHidKey)
    val curOnInputText by rememberUpdatedState(onInputText)

    var editTextRef by remember { mutableStateOf<EditText?>(null) }
    var draftText by remember { mutableStateOf("") }
    var lastLiveSnapshot by remember { mutableStateOf(IME_SENTINEL) }
    var suppressWatcher by remember { mutableStateOf(false) }

    fun releaseOneShotModifiers() {
        for (mod in ModifierKey.entries) {
            if (modifierStates[mod] == ModifierLatchState.ONE_SHOT) {
                curOnHidKey(mod.scan, mod.extended, false)
                onModifierStateChange(mod, ModifierLatchState.OFF)
            }
        }
    }

    fun sendQuickTapKey(scan: Int, extended: Boolean) {
        if (!curEnabled) {
            view.performNectAdaRejectHaptic()
            return
        }
        view.performNectAdaTapHaptic()
        curOnHidKey(scan, extended, true)
        curOnHidKey(scan, extended, false)
        releaseOneShotModifiers()
    }

    fun toggleStickyModifier(mod: ModifierKey) {
        if (!curEnabled) {
            view.performNectAdaRejectHaptic()
            return
        }
        view.performNectAdaTapHaptic()
        val cur = modifierStates[mod] ?: ModifierLatchState.OFF
        if (cur == ModifierLatchState.OFF) {
            curOnHidKey(mod.scan, mod.extended, true)
            onModifierStateChange(mod, ModifierLatchState.ONE_SHOT)
        } else {
            curOnHidKey(mod.scan, mod.extended, false)
            onModifierStateChange(mod, ModifierLatchState.OFF)
        }
    }

    fun resetEditFieldForMode(et: EditText, isLive: Boolean) {
        suppressWatcher = true
        if (isLive) {
            lastLiveSnapshot = IME_SENTINEL
            et.setText(IME_SENTINEL)
            et.setSelection(IME_SENTINEL.length)
        } else {
            draftText = ""
            et.setText("")
            et.setSelection(0)
        }
        suppressWatcher = false
    }

    LaunchedEffect(liveMode, editTextRef) {
        val et = editTextRef ?: return@LaunchedEffect
        resetEditFieldForMode(et, liveMode)
    }

    DisposableEffect(Unit) {
        onDispose {
            val imm = context.getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
            val token = editTextRef?.windowToken ?: view.windowToken
            imm?.hideSoftInputFromWindow(token, 0)
            // Restore immersive system bars after Gboard closes.
            activity?.window?.let { win ->
                WindowCompat.getInsetsController(win, view)
                    .hide(WindowInsetsCompat.Type.systemBars())
            }
        }
    }

    Column(
        modifier = modifier
            .border(1.dp, InputOledPalette.Border)
            .background(InputOledPalette.Canvas)
            .padding(8.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        // PC modifier & navigation shortcut bar sitting directly above the input field / Gboard
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(4.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            InputChipButton(
                label = "ESC",
                accent = InputOledPalette.InkStrong,
                border = InputOledPalette.Border,
                surface = InputOledPalette.Canvas,
                onClick = { sendQuickTapKey(0x01, false) }
            )
            InputChipButton(
                label = "TAB",
                accent = InputOledPalette.InkStrong,
                border = InputOledPalette.Border,
                surface = InputOledPalette.Canvas,
                onClick = { sendQuickTapKey(0x0F, false) }
            )
            for (mod in listOf(ModifierKey.CTRL, ModifierKey.ALT, ModifierKey.WIN)) {
                val active = (modifierStates[mod] ?: ModifierLatchState.OFF) != ModifierLatchState.OFF
                InputChipButton(
                    label = mod.label,
                    accent = if (active) InputOledPalette.Amber else InputOledPalette.InkPrimary,
                    border = if (active) InputOledPalette.AmberBorder else InputOledPalette.Border,
                    surface = if (active) InputOledPalette.AmberSurface else InputOledPalette.Canvas,
                    onClick = { toggleStickyModifier(mod) }
                )
            }
            Spacer(modifier = Modifier.weight(1f))
            InputChipButton(
                label = "←",
                accent = InputOledPalette.InkStrong,
                border = InputOledPalette.Border,
                surface = InputOledPalette.Canvas,
                onClick = { sendQuickTapKey(0x4B, true) }
            )
            InputChipButton(
                label = "↑",
                accent = InputOledPalette.InkStrong,
                border = InputOledPalette.Border,
                surface = InputOledPalette.Canvas,
                onClick = { sendQuickTapKey(0x48, true) }
            )
            InputChipButton(
                label = "↓",
                accent = InputOledPalette.InkStrong,
                border = InputOledPalette.Border,
                surface = InputOledPalette.Canvas,
                onClick = { sendQuickTapKey(0x50, true) }
            )
            InputChipButton(
                label = "→",
                accent = InputOledPalette.InkStrong,
                border = InputOledPalette.Border,
                surface = InputOledPalette.Canvas,
                onClick = { sendQuickTapKey(0x4D, true) }
            )
            InputChipButton(
                label = "BKSP",
                accent = InputOledPalette.InkStrong,
                border = InputOledPalette.Border,
                surface = InputOledPalette.Canvas,
                onClick = { sendQuickTapKey(0x0E, false) }
            )
            InputChipButton(
                label = "RET",
                accent = InputOledPalette.Cyan,
                border = InputOledPalette.CyanBorder,
                surface = InputOledPalette.CyanSurface,
                onClick = { sendQuickTapKey(0x1C, false) }
            )
        }

        // No-extract-UI EditText row + LIVE/DRAFT mode toggle + SEND/CLOSE
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            InputChipButton(
                label = if (liveMode) "LIVE" else "DRAFT",
                accent = if (liveMode) InputOledPalette.LiveGreen else InputOledPalette.Gold,
                border = if (liveMode) InputOledPalette.LiveBorder else InputOledPalette.GoldBorder,
                surface = if (liveMode) InputOledPalette.LiveSurface else InputOledPalette.GoldSurface,
                onClick = onToggleLiveMode
            )

            Box(
                modifier = Modifier
                    .weight(1f)
                    .height(36.dp)
                    .border(1.dp, InputOledPalette.CyanBorder)
                    .background(InputOledPalette.Canvas)
                    .padding(horizontal = 8.dp),
                contentAlignment = Alignment.CenterStart
            ) {
                AndroidView(
                    modifier = Modifier.fillMaxWidth(),
                    factory = { ctx ->
                        EditText(ctx).apply {
                            background = null
                            setPadding(0, 4, 0, 4)
                            setTextColor(0xFFD4D4D8.toInt())
                            setHintTextColor(0xFF52525B.toInt())
                            typeface = Typeface.MONOSPACE
                            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
                            isSingleLine = true
                            inputType = InputType.TYPE_CLASS_TEXT or
                                InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
                            // Critical: prevents Android/Gboard from opening fullscreen white Extract UI in landscape!
                            imeOptions = EditorInfo.IME_ACTION_SEND or
                                EditorInfo.IME_FLAG_NO_EXTRACT_UI or
                                EditorInfo.IME_FLAG_NO_FULLSCREEN

                            setOnEditorActionListener { _, actionId, event ->
                                val isEnter = actionId == EditorInfo.IME_ACTION_SEND ||
                                    actionId == EditorInfo.IME_ACTION_DONE ||
                                    (event?.keyCode == KeyEvent.KEYCODE_ENTER && event.action == KeyEvent.ACTION_DOWN)
                                if (isEnter) {
                                    if (curLiveMode) {
                                        sendQuickTapKey(0x1C, false)
                                        resetEditFieldForMode(this, true)
                                    } else {
                                        val toSend = text?.toString().orEmpty()
                                        if (toSend.isNotEmpty() && curEnabled) {
                                            curOnInputText(toSend)
                                            releaseOneShotModifiers()
                                        }
                                        resetEditFieldForMode(this, false)
                                    }
                                    true
                                } else {
                                    false
                                }
                            }

                            setOnKeyListener { _, keyCode, event ->
                                if (keyCode == KeyEvent.KEYCODE_DEL &&
                                    event.action == KeyEvent.ACTION_DOWN &&
                                    curLiveMode &&
                                    (text == null || text.toString() == IME_SENTINEL || text.isEmpty())
                                ) {
                                    sendQuickTapKey(0x0E, false)
                                    true
                                } else {
                                    false
                                }
                            }

                            addTextChangedListener(object : TextWatcher {
                                override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
                                override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
                                override fun afterTextChanged(s: Editable?) {
                                    if (suppressWatcher) return
                                    val nowText = s?.toString().orEmpty()
                                    if (!curLiveMode) {
                                        draftText = nowText
                                        return
                                    }
                                    val diff = computeImeTextDiff(lastLiveSnapshot, nowText)
                                    if (curEnabled) {
                                        repeat(diff.backspaces) {
                                            curOnHidKey(0x0E, false, true)
                                            curOnHidKey(0x0E, false, false)
                                        }
                                        if (diff.insertText.isNotEmpty()) {
                                            curOnInputText(diff.insertText)
                                            releaseOneShotModifiers()
                                        }
                                    }
                                    val needSentinelReset = !nowText.startsWith(IME_SENTINEL) ||
                                        (nowText.length > 36 && nowText.endsWith(' '))
                                    if (needSentinelReset) {
                                        val keptTail = if (!nowText.startsWith(IME_SENTINEL)) {
                                            IME_SENTINEL + nowText
                                        } else {
                                            IME_SENTINEL
                                        }
                                        suppressWatcher = true
                                        lastLiveSnapshot = keptTail
                                        setText(keptTail)
                                        setSelection(keptTail.length)
                                        suppressWatcher = false
                                    } else {
                                        lastLiveSnapshot = nowText
                                    }
                                }
                            })

                            editTextRef = this
                            resetEditFieldForMode(this, curLiveMode)
                            post {
                                requestFocus()
                                val imm = ctx.getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
                                imm?.showSoftInput(this, InputMethodManager.SHOW_IMPLICIT)
                            }
                        }
                    },
                    update = { et ->
                        et.hint = if (liveMode) {
                            "TYPE OR SWIPE (STREAMS LIVE TO PC)..."
                        } else {
                            "COMPOSE MESSAGE, TAP SEND..."
                        }
                        et.inputType = if (liveMode) {
                            InputType.TYPE_CLASS_TEXT
                        } else {
                            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_AUTO_CORRECT
                        }
                    }
                )
            }

            if (!liveMode) {
                InputChipButton(
                    label = "SEND ↵",
                    accent = InputOledPalette.Cyan,
                    border = InputOledPalette.CyanBorder,
                    surface = InputOledPalette.CyanSurface,
                    onClick = {
                        val toSend = draftText
                        if (toSend.isNotEmpty() && curEnabled) {
                            view.performNectAdaConfirmHaptic()
                            curOnInputText(toSend)
                            releaseOneShotModifiers()
                        } else {
                            view.performNectAdaTapHaptic()
                        }
                        editTextRef?.let { resetEditFieldForMode(it, false) }
                    }
                )
            }

            InputChipButton(
                label = "HIDE IME",
                accent = InputOledPalette.InkPrimary,
                border = InputOledPalette.BorderPressed,
                surface = InputOledPalette.Canvas,
                onClick = onClose
            )
        }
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
            surface = InputOledPalette.Canvas,
            onClick = {
                view.performNectAdaTapHaptic()
                onUpdateConfig(config.copy(touchpadHz = config.touchpadHz.next()))
            }
        )
        InputChipButton(
            label = if (config.modifierHoldOnly) "MOD:HOLD" else "MOD:TOGGLE",
            accent = if (config.modifierHoldOnly) InputOledPalette.LiveGreen else InputOledPalette.Amber,
            border = if (config.modifierHoldOnly) InputOledPalette.LiveBorder else InputOledPalette.AmberBorder,
            surface = InputOledPalette.Canvas,
            onClick = {
                view.performNectAdaTapHaptic()
                onUpdateConfig(config.copy(modifierHoldOnly = !config.modifierHoldOnly))
            }
        )

        InputChipButton(
            label = String.format(Locale.US, "SPD %.2fx", config.pointerSpeed),
            accent = InputOledPalette.InkStrong,
            border = InputOledPalette.GoldBorder,
            surface = InputOledPalette.Canvas,
            onClick = {
                view.performNectAdaTapHaptic()
                onUpdateConfig(config.copy(pointerSpeed = nextPreset(config.pointerSpeed, speedPresets)))
            }
        )
        InputChipButton(
            label = String.format(Locale.US, "SCR %.1fx", config.scrollSpeed),
            accent = InputOledPalette.InkStrong,
            border = InputOledPalette.GoldBorder,
            surface = InputOledPalette.Canvas,
            onClick = {
                view.performNectAdaTapHaptic()
                onUpdateConfig(config.copy(scrollSpeed = nextPreset(config.scrollSpeed, scrollPresets)))
            }
        )
        InputChipButton(
            label = if (config.naturalScroll) "NAT:ON" else "NAT:OFF",
            accent = if (config.naturalScroll) InputOledPalette.Cyan else InputOledPalette.InkPrimary,
            border = if (config.naturalScroll) InputOledPalette.CyanBorder else InputOledPalette.Border,
            surface = InputOledPalette.Canvas,
            onClick = {
                view.performNectAdaTapHaptic()
                onUpdateConfig(config.copy(naturalScroll = !config.naturalScroll))
            }
        )
        InputChipButton(
            label = if (config.tapToClick) "TAP:ON" else "TAP:OFF",
            accent = if (config.tapToClick) InputOledPalette.LiveGreen else InputOledPalette.InkPrimary,
            border = if (config.tapToClick) InputOledPalette.LiveBorder else InputOledPalette.Border,
            surface = InputOledPalette.Canvas,
            onClick = {
                view.performNectAdaTapHaptic()
                onUpdateConfig(config.copy(tapToClick = !config.tapToClick))
            }
        )
        InputChipButton(
            label = if (config.pointerAccel) "ACCEL:ON" else "ACCEL:OFF",
            accent = if (config.pointerAccel) InputOledPalette.LiveGreen else InputOledPalette.InkPrimary,
            border = if (config.pointerAccel) InputOledPalette.LiveBorder else InputOledPalette.Border,
            surface = InputOledPalette.Canvas,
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
            .border(1.dp, InputOledPalette.GoldBorder)
            .background(InputOledPalette.GoldSurface)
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
                color = InputOledPalette.Gold,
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
                        .border(1.dp, InputOledPalette.GoldBorder)
                        .background(InputOledPalette.Canvas)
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
                    accent = InputOledPalette.Gold,
                    border = InputOledPalette.GoldBorder,
                    surface = InputOledPalette.Canvas,
                    onClick = onToggleOrientation
                )
                InputChipButton(
                    label = "SWAP",
                    accent = InputOledPalette.InkStrong,
                    border = InputOledPalette.BorderPressed,
                    surface = InputOledPalette.Canvas,
                    onClick = onSwap
                )
            }
            InputChipButton(
                label = "RESET",
                accent = InputOledPalette.InkPrimary,
                border = InputOledPalette.BorderPressed,
                surface = InputOledPalette.Canvas,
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
                else -> InputOledPalette.Amber
            }
            val overlayTint = when {
                isDragging -> Color(0x55141106)
                isDropTarget -> Color(0x5507140A)
                else -> Color(0x44000000)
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
                        .background(Color(0xD9000000))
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
                                .background(InputOledPalette.Canvas)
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
                .background(InputOledPalette.Canvas)
                .border(1.dp, if (active) InputOledPalette.Gold else InputOledPalette.Amber)
                .padding(horizontal = 2.dp, vertical = 8.dp)
        ) {
            Text(
                text = if (active) "$pct" else "┃",
                color = if (active) InputOledPalette.Gold else InputOledPalette.Amber,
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
            .height(20.dp)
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
                .background(InputOledPalette.Canvas)
                .border(1.dp, if (active) InputOledPalette.Gold else InputOledPalette.Amber)
                .padding(horizontal = 10.dp, vertical = 1.dp)
        ) {
            Text(
                text = if (active) "${pct}% / ${100 - pct}%" else "━━━",
                color = if (active) InputOledPalette.Gold else InputOledPalette.Amber,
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
