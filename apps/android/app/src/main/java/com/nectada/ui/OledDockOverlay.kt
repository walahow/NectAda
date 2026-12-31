package com.nectada.ui

import android.app.Activity
import android.content.pm.ActivityInfo
import android.os.Build
import android.view.Display
import android.view.HapticFeedbackConstants
import android.view.WindowManager
import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.displayCutoutPadding
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.DropdownMenu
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.zIndex
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.nectada.net.CameraLens
import com.nectada.net.ClipboardKind
import com.nectada.net.DockAction
import com.nectada.net.DockMacroAccent
import com.nectada.net.DockMacroButton
import com.nectada.net.HidButton
import com.nectada.net.StratagemDir
import com.nectada.net.TouchPhase
import com.nectada.service.DockUiState
import com.nectada.service.LinkUiState
import kotlinx.coroutines.delay
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

private enum class DockTab(val label: String, val subtitle: String) {
    DECK("DECK", "TOUCH BAR"),
    HD2("HD2", "STRATAGEMS"),
    INPUT("KB+PAD", "KEYBOARD + PAD"),
    DISPLAY("DISPLAY", "EXTENDED SCREEN")
}

private enum class DockBrightness(val label: String, val screenBrightness: Float) {
    DIM("DIM", 0.08f),
    MID("MID", 0.22f),
    HIGH("BRIGHT", 0.45f);

    fun next(): DockBrightness = when (this) {
        DIM -> MID
        MID -> HIGH
        HIGH -> DIM
    }
}

private enum class BurnInSleepTimeout(val label: String, val sleepMs: Long?) {
    SEC_30("30S", 30_000L),
    SEC_60("60S", 60_000L),
    MIN_2("2M", 120_000L),
    STAY_ON("STAY", null);

    fun next(): BurnInSleepTimeout = when (this) {
        SEC_30 -> SEC_60
        SEC_60 -> MIN_2
        MIN_2 -> STAY_ON
        STAY_ON -> SEC_30
    }
}

private object DockOledColors {
    val Canvas = Color(0xFF000000)
    val Border = Color(0xFF222228)
    val BorderPressed = Color(0xFF52525B)
    val BorderLive = Color(0xFF1A4D26)
    val BorderAmber = Color(0xFF5A370D)
    val SurfacePressed = Color(0xFF101014)
    val SurfaceLive = Color(0xFF07140A)
    val SurfaceAmber = Color(0xFF140D04)
    val InkPrimary = Color(0xFFA1A1AA)
    val InkStrong = Color(0xFFD4D4D8)
    val InkMuted = Color(0xFF52525B)
    val LiveGreen = Color(0xFF239E3B)
    val Amber = Color(0xFFD97706)
    val Gold = Color(0xFFC9B269)
    val GoldBorder = Color(0xFF5A4E27)
    val GoldSurface = Color(0xFF141106)
    val Cyan = Color(0xFF49ADC9)
    val CyanBorder = Color(0xFF1F4B58)
    val CyanSurface = Color(0xFF061317)
    val OffDot = Color(0xFF32323A)
}

/**
 * Rotation-adaptive OLED Dock Mode inspired by the MacBook Pro Touch Bar:
 * - Multi-layer OLED burn-in protection:
 *   1. Auto-dim -> pure #000000 deep sleep (0 lit pixels) with 1-tap safe wake
 *   2. Dim-by-default luminance (DIM / MID / BRIGHT)
 *   3. Hairline-only monochrome palette (no solid bright white/blue fills)
 *   4. Continuous orbital pixel drift (±6 dp every 45 s while awake)
 * - Live SMTC Media control + Now Playing (Spotify, YouTube, YouTube Music)
 * - Live Windows Clipboard preview (with privacy mask & password-manager protection)
 * - Bidirectionally synced NectAda hardware toggles (MIC, SPK, CAM, TORCH, LENS)
 * - Native Touch Bar Windows quick actions (ESC, SNIP, TASK, EMOJI, DESK, LOCK)
 */
@Composable
fun OledDockOverlay(
    state: LinkUiState,
    onDockAction: (DockAction) -> Unit,
    onRunStratagem: (List<StratagemDir>, Boolean) -> Unit,
    onRunCustomMacro: (String) -> Unit,
    onHidMouseMove: (Int, Int) -> Unit,
    onHidMouseMoveAbs: (Int, Int) -> Unit,
    onHidTouchContact: (Int, TouchPhase, Int, Int) -> Unit,
    onHidMouseButton: (HidButton, Boolean) -> Unit,
    onHidMouseWheel: (Int, Int) -> Unit,
    onHidKey: (Int, Boolean, Boolean) -> Unit,
    onHidReleaseAll: () -> Unit,
    onInputText: (String) -> Unit,
    onRequestDisplayKeyframe: () -> Unit,
    onSetDisplayActive: (Boolean) -> Unit,
    onExit: () -> Unit
) {
    val context = LocalContext.current
    val activity = context as? Activity
    val view = LocalView.current

    var activeTab by remember { mutableStateOf(DockTab.DECK) }
    var deckLayout by remember { mutableStateOf(DockLayoutStore.load(context)) }
    var deckEditing by remember { mutableStateOf(false) }
    var inputConfig by remember { mutableStateOf(InputPadPrefsStore.load(context)) }
    var inputEditing by remember { mutableStateOf(false) }
    var inputImeOpen by remember { mutableStateOf(false) }
    var inputTuningOpen by remember { mutableStateOf(false) }
    var hd2UseArrows by remember { mutableStateOf(Hd2LoadoutStore.loadUseArrows(context)) }
    var hd2LoadoutIds by remember { mutableStateOf(Hd2LoadoutStore.loadLoadoutIds(context)) }
    val hd2Loadout = remember(hd2LoadoutIds) { Hd2StratagemCatalog.resolveLoadout(hd2LoadoutIds) }
    var hd2Editing by remember { mutableStateOf(false) }
    var hd2ActiveStratagem by remember { mutableStateOf<Hd2StratagemDef?>(null) }
    var hd2TransmitTick by remember { mutableIntStateOf(0) }

    var brightness by remember { mutableStateOf(DockBrightness.DIM) }
    var sleepTimeout by remember { mutableStateOf(BurnInSleepTimeout.SEC_60) }
    var maskClipboard by remember { mutableStateOf(false) }

    LaunchedEffect(hd2TransmitTick) {
        val strat = hd2ActiveStratagem ?: return@LaunchedEffect
        delay(strat.transmitDurationMs)
        hd2ActiveStratagem = null
    }

    // Burn-in protection timers: activityTick resets on every touch.
    var activityTick by remember { mutableIntStateOf(0) }
    var isSoftDimmed by remember { mutableStateOf(false) }
    var isDeepSleeping by remember { mutableStateOf(false) }

    val isLiveDisplayStreaming = activeTab == DockTab.DISPLAY && state.isLinked && state.display.active

    LaunchedEffect(
        activityTick,
        sleepTimeout,
        hd2Editing,
        deckEditing,
        inputEditing,
        inputImeOpen,
        inputTuningOpen,
        isLiveDisplayStreaming
    ) {
        isSoftDimmed = false
        isDeepSleeping = false
        if (hd2Editing || deckEditing || inputEditing || inputImeOpen || inputTuningOpen || isLiveDisplayStreaming) {
            return@LaunchedEffect
        }
        val totalMs = sleepTimeout.sleepMs ?: return@LaunchedEffect
        val softDimMs = minOf(20_000L, totalMs / 2L)
        delay(softDimMs)
        isSoftDimmed = true
        delay((totalMs - softDimMs).coerceAtLeast(1_000L))
        isDeepSleeping = true
    }

    LaunchedEffect(isDeepSleeping) {
        if (isDeepSleeping) {
            onHidReleaseAll()
        }
    }

    // Subtle 8-point orbital pixel drift (±6 dp every 45 s) while awake to prevent hairline burn-in.
    var driftIndex by remember { mutableIntStateOf(0) }
    LaunchedEffect(isDeepSleeping) {
        if (isDeepSleeping) return@LaunchedEffect
        while (true) {
            delay(45_000L)
            driftIndex = (driftIndex + 1) % 8
        }
    }
    val driftOffsets = remember {
        listOf(
            0f to 0f,
            4f to 2f,
            6f to 0f,
            4f to -3f,
            0f to -5f,
            -4f to -3f,
            -6f to 0f,
            -4f to 3f
        )
    }
    val (driftX, driftY) = driftOffsets[driftIndex]

    // Live wall-clock string updated every 15 seconds.
    var clockText by remember { mutableStateOf(formatClockNow()) }
    LaunchedEffect(Unit) {
        while (true) {
            clockText = formatClockNow()
            delay(15_000L)
        }
    }

    val contentAlpha by animateFloatAsState(
        targetValue = when {
            isDeepSleeping -> 0f
            isSoftDimmed -> 0.34f
            else -> 1f
        },
        animationSpec = tween(durationMillis = if (isDeepSleeping) 550 else 220),
        label = "dockOledAlpha"
    )

    // Keep brightness & refresh rate synced:
    // - Live Extended Display: normal brightness + 60 Hz (or user Hz)
    // - KB+PAD mode: dim OLED luminance + user-selected touchpad Hz (60/90/120/MAX) for smooth cursor
    // - Static Deck/HD2 modes: dim OLED luminance + minimum refresh rate for battery & burn-in safety
    LaunchedEffect(activity, brightness, isDeepSleeping, isLiveDisplayStreaming, activeTab, inputConfig.touchpadHz) {
        val window = activity?.window ?: return@LaunchedEffect
        val display: Display? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            activity.display ?: view.display
        } else {
            @Suppress("DEPRECATION")
            activity.windowManager.defaultDisplay
        }
        val currentMode = display?.mode
        val supportedModes = display?.supportedModes?.toList()
        val sameResModes = supportedModes?.filter { mode ->
            currentMode == null ||
                (mode.physicalWidth == currentMode.physicalWidth &&
                    mode.physicalHeight == currentMode.physicalHeight)
        }
        val modePool: List<Display.Mode>? = sameResModes?.takeIf { it.isNotEmpty() } ?: supportedModes
        val targetMode = when {
            isDeepSleeping -> modePool?.minByOrNull { it.refreshRate }
            activeTab == DockTab.INPUT -> {
                when (val hz = inputConfig.touchpadHz) {
                    TouchpadHzMode.MAX -> modePool?.maxByOrNull { it.refreshRate }
                    else -> modePool?.minByOrNull { kotlin.math.abs(it.refreshRate - hz.targetHz) }
                }
            }
            isLiveDisplayStreaming -> modePool?.minByOrNull { kotlin.math.abs(it.refreshRate - 60f) }
            else -> modePool?.minByOrNull { it.refreshRate }
        }
        window.attributes = window.attributes.apply {
            screenBrightness = when {
                isLiveDisplayStreaming -> WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE
                isDeepSleeping -> 0.01f
                else -> brightness.screenBrightness
            }
            if (targetMode != null) {
                preferredDisplayModeId = targetMode.modeId
                preferredRefreshRate = targetMode.refreshRate
            }
        }
    }

    // Immersive OLED landscape-only window setup + clean teardown on exit.
    DisposableEffect(activity, view) {
        val window = activity?.window
        val prevOrientation =
            activity?.requestedOrientation ?: ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
        activity?.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        val prevBrightness =
            window?.attributes?.screenBrightness ?: WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE
        val prevDisplayModeId = window?.attributes?.preferredDisplayModeId ?: 0
        val prevRefreshRate = window?.attributes?.preferredRefreshRate ?: 0f
        @Suppress("DEPRECATION")
        val prevNavColor = window?.navigationBarColor ?: android.graphics.Color.TRANSPARENT
        @Suppress("DEPRECATION")
        val prevStatusColor = window?.statusBarColor ?: android.graphics.Color.TRANSPARENT
        val prevNavContrast = if (window != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            window.isNavigationBarContrastEnforced
        } else {
            true
        }
        val prevStatusContrast = if (window != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            window.isStatusBarContrastEnforced
        } else {
            true
        }
        val prevCutoutMode = if (window != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            window.attributes.layoutInDisplayCutoutMode
        } else {
            0
        }

        if (window != null) {
            val display: Display? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                activity.display ?: view.display
            } else {
                @Suppress("DEPRECATION")
                activity.windowManager.defaultDisplay
            }
            val currentMode = display?.mode
            val supportedModes = display?.supportedModes
            val lowestMode = supportedModes
                ?.filter { mode ->
                    currentMode == null ||
                        (mode.physicalWidth == currentMode.physicalWidth &&
                            mode.physicalHeight == currentMode.physicalHeight)
                }
                ?.minByOrNull { it.refreshRate }
                ?: supportedModes?.minByOrNull { it.refreshRate }

            window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            WindowCompat.setDecorFitsSystemWindows(window, false)
            window.decorView.setBackgroundColor(android.graphics.Color.BLACK)
            @Suppress("DEPRECATION")
            window.navigationBarColor = android.graphics.Color.BLACK
            @Suppress("DEPRECATION")
            window.statusBarColor = android.graphics.Color.BLACK
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                window.isNavigationBarContrastEnforced = false
                window.isStatusBarContrastEnforced = false
            }
            window.attributes = window.attributes.apply {
                screenBrightness = brightness.screenBrightness
                if (lowestMode != null) {
                    preferredDisplayModeId = lowestMode.modeId
                    preferredRefreshRate = lowestMode.refreshRate
                }
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                    layoutInDisplayCutoutMode =
                        WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
                } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                    layoutInDisplayCutoutMode =
                        WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
                }
            }
            val controller = WindowCompat.getInsetsController(window, view)
            controller.systemBarsBehavior =
                WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            controller.hide(WindowInsetsCompat.Type.systemBars())
        }

        onDispose {
            onHidReleaseAll()
            activity?.requestedOrientation = prevOrientation
            if (window != null) {
                val controller = WindowCompat.getInsetsController(window, view)
                controller.show(WindowInsetsCompat.Type.systemBars())
                WindowCompat.setDecorFitsSystemWindows(window, true)
                @Suppress("DEPRECATION")
                window.navigationBarColor = prevNavColor
                @Suppress("DEPRECATION")
                window.statusBarColor = prevStatusColor
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    window.isNavigationBarContrastEnforced = prevNavContrast
                    window.isStatusBarContrastEnforced = prevStatusContrast
                }
                window.attributes = window.attributes.apply {
                    screenBrightness = prevBrightness
                    preferredDisplayModeId = prevDisplayModeId
                    preferredRefreshRate = prevRefreshRate
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                        layoutInDisplayCutoutMode = prevCutoutMode
                    }
                }
                window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            }
        }
    }

    BackHandler {
        if (inputImeOpen) {
            inputImeOpen = false
        } else if (inputTuningOpen) {
            inputTuningOpen = false
        } else if (inputEditing) {
            inputEditing = false
        } else if (deckEditing) {
            deckEditing = false
        } else if (hd2Editing) {
            hd2Editing = false
        } else {
            onHidReleaseAll()
            onExit()
        }
    }

    fun updateDeckLayout(next: DockLayoutConfig) {
        val clean = next.sanitized()
        deckLayout = clean
        DockLayoutStore.save(context, clean)
    }

    fun updateInputConfig(next: InputPadConfig) {
        val clean = next.sanitized()
        inputConfig = clean
        InputPadPrefsStore.save(context, clean)
    }

    fun selectTab(next: DockTab) {
        activityTick++
        view.performNectAdaTapHaptic()
        if (activeTab == DockTab.INPUT && next != DockTab.INPUT) {
            onHidReleaseAll()
        }
        hd2Editing = false
        deckEditing = false
        inputEditing = false
        inputImeOpen = false
        inputTuningOpen = false
        activeTab = next
    }

    fun fireAction(action: DockAction) {
        activityTick++
        if (!state.isLinked) {
            view.performNectAdaRejectHaptic()
            return
        }
        view.performNectAdaTapHaptic()
        onDockAction(action)
    }

    fun fireCustomMacro(button: DockMacroButton) {
        activityTick++
        if (!state.isLinked) {
            view.performNectAdaRejectHaptic()
            return
        }
        view.performNectAdaTapHaptic()
        if (state.dock.customMacrosSynced) {
            onRunCustomMacro(button.id)
        } else {
            val fallback = legacyPresetActionForId(button.id)
            if (fallback != null) {
                onDockAction(fallback)
            } else {
                onRunCustomMacro(button.id)
            }
        }
    }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(DockOledColors.Canvas)
            .pointerInput(Unit) {
                awaitPointerEventScope {
                    while (true) {
                        val event = awaitPointerEvent(PointerEventPass.Initial)
                        if (event.changes.any { it.pressed }) {
                            activityTick++
                        }
                    }
                }
            }
    ) {
        BoxWithConstraints(
            modifier = Modifier
                .fillMaxSize()
                .then(
                    if (isLiveDisplayStreaming) {
                        Modifier
                    } else {
                        Modifier
                            .displayCutoutPadding()
                            .padding(horizontal = 12.dp, vertical = 10.dp)
                            .offset { IntOffset(driftX.dp.roundToPx(), driftY.dp.roundToPx()) }
                    }
                )
                .graphicsLayer { alpha = contentAlpha }
        ) {
            val dock = state.dock

            when (activeTab) {
                DockTab.HD2 -> {
                    Hd2StratagemDeckSection(
                        state = state,
                        isLandscape = true,
                        topBar = {
                            DockTopBar(
                                state = state,
                                clockText = clockText,
                                activeTab = DockTab.HD2,
                                brightness = brightness,
                                sleepTimeout = sleepTimeout,
                                compact = false,
                                deckEditing = false,
                                onEscape = { fireAction(DockAction.KEY_ESCAPE) },
                                onSelectTab = ::selectTab,
                                onToggleDeckEdit = null,
                                onCycleBrightness = {
                                    activityTick++
                                    view.performNectAdaTapHaptic()
                                    brightness = brightness.next()
                                },
                                onCycleSleep = {
                                    activityTick++
                                    view.performNectAdaTapHaptic()
                                    sleepTimeout = sleepTimeout.next()
                                },
                                onExit = {
                                    view.performNectAdaTapHaptic()
                                    onHidReleaseAll()
                                    onExit()
                                }
                            )
                        },
                        loadout = hd2Loadout,
                        useArrows = hd2UseArrows,
                        activeStratagemId = hd2ActiveStratagem?.id,
                        editing = hd2Editing,
                        onToggleInputMode = {
                            activityTick++
                            view.performNectAdaTapHaptic()
                            val next = !hd2UseArrows
                            hd2UseArrows = next
                            Hd2LoadoutStore.saveUseArrows(context, next)
                        },
                        onOpenEditor = {
                            activityTick++
                            view.performNectAdaTapHaptic()
                            hd2Editing = true
                        },
                        onCloseEditor = {
                            activityTick++
                            view.performNectAdaConfirmHaptic()
                            hd2Editing = false
                        },
                        onSaveLoadoutIds = { ids ->
                            activityTick++
                            hd2LoadoutIds = ids
                            Hd2LoadoutStore.saveLoadoutIds(context, ids)
                        },
                        onFireStratagem = { strat ->
                            activityTick++
                            if (!state.isLinked) {
                                view.performNectAdaRejectHaptic()
                                return@Hd2StratagemDeckSection
                            }
                            view.performNectAdaConfirmHaptic()
                            hd2ActiveStratagem = strat
                            hd2TransmitTick++
                            onRunStratagem(strat.sequence, hd2UseArrows)
                        }
                    )
                }

                DockTab.INPUT -> {
                    InputDockSection(
                        state = state,
                        topBar = {
                            DockTopBar(
                                state = state,
                                clockText = clockText,
                                activeTab = DockTab.INPUT,
                                brightness = brightness,
                                sleepTimeout = sleepTimeout,
                                compact = false,
                                deckEditing = inputEditing,
                                onEscape = { fireAction(DockAction.KEY_ESCAPE) },
                                onSelectTab = ::selectTab,
                                onToggleDeckEdit = {
                                    activityTick++
                                    view.performNectAdaConfirmHaptic()
                                    inputImeOpen = false
                                    inputTuningOpen = false
                                    inputEditing = !inputEditing
                                },
                                onCycleBrightness = {
                                    activityTick++
                                    view.performNectAdaTapHaptic()
                                    brightness = brightness.next()
                                },
                                onCycleSleep = {
                                    activityTick++
                                    view.performNectAdaTapHaptic()
                                    sleepTimeout = sleepTimeout.next()
                                },
                                onExit = {
                                    view.performNectAdaTapHaptic()
                                    onHidReleaseAll()
                                    onExit()
                                }
                            )
                        },
                        config = inputConfig,
                        editing = inputEditing,
                        imeOpen = inputImeOpen,
                        tuningOpen = inputTuningOpen,
                        onUpdateConfig = ::updateInputConfig,
                        onResetLayout = {
                            inputConfig = InputPadPrefsStore.resetLayout(context, inputConfig)
                        },
                        onToggleIme = { open ->
                            activityTick++
                            if (open) {
                                inputEditing = false
                                inputTuningOpen = false
                            }
                            inputImeOpen = open
                        },
                        onToggleTuning = {
                            activityTick++
                            if (!inputTuningOpen) {
                                inputEditing = false
                                inputImeOpen = false
                            }
                            inputTuningOpen = !inputTuningOpen
                        },
                        onActivity = { activityTick++ },
                        onHidMouseMove = onHidMouseMove,
                        onHidMouseButton = onHidMouseButton,
                        onHidMouseWheel = onHidMouseWheel,
                        onHidKey = onHidKey,
                        onHidReleaseAll = onHidReleaseAll,
                        onInputText = onInputText
                    )
                }

                DockTab.DISPLAY -> {
                    DisplayDockSection(
                        state = state,
                        topBar = {
                            DockTopBar(
                                state = state,
                                clockText = clockText,
                                activeTab = DockTab.DISPLAY,
                                brightness = brightness,
                                sleepTimeout = sleepTimeout,
                                compact = false,
                                deckEditing = false,
                                onEscape = { fireAction(DockAction.KEY_ESCAPE) },
                                onSelectTab = ::selectTab,
                                onToggleDeckEdit = null,
                                onCycleBrightness = {
                                    activityTick++
                                    view.performNectAdaTapHaptic()
                                    brightness = brightness.next()
                                },
                                onCycleSleep = {
                                    activityTick++
                                    view.performNectAdaTapHaptic()
                                    sleepTimeout = sleepTimeout.next()
                                },
                                onExit = {
                                    view.performNectAdaTapHaptic()
                                    onHidReleaseAll()
                                    onExit()
                                }
                            )
                        },
                        modeDropdown = {
                            DockModeDropdown(
                                activeTab = DockTab.DISPLAY,
                                compactHeight = true,
                                onSelectTab = ::selectTab
                            )
                        },
                        inputConfig = inputConfig,
                        onHidMouseMove = onHidMouseMove,
                        onHidMouseMoveAbs = onHidMouseMoveAbs,
                        onHidTouchContact = onHidTouchContact,
                        onHidMouseButton = onHidMouseButton,
                        onHidMouseWheel = onHidMouseWheel,
                        onHidReleaseAll = onHidReleaseAll,
                        onRequestKeyframe = onRequestDisplayKeyframe,
                        onSetDisplayActive = onSetDisplayActive,
                        onExit = {
                            view.performNectAdaTapHaptic()
                            onHidReleaseAll()
                            onExit()
                        }
                    )
                }

                DockTab.DECK -> {
                    LandscapeDockLayout(
                        state = state,
                        dock = dock,
                        layout = deckLayout,
                        editing = deckEditing,
                        clockText = clockText,
                        activeTab = activeTab,
                        brightness = brightness,
                        sleepTimeout = sleepTimeout,
                        maskClipboard = maskClipboard,
                        onSelectTab = ::selectTab,
                        onToggleEditing = {
                            activityTick++
                            view.performNectAdaConfirmHaptic()
                            deckEditing = !deckEditing
                        },
                        onUpdateLayout = ::updateDeckLayout,
                        onResetLayout = {
                            activityTick++
                            view.performNectAdaConfirmHaptic()
                            deckLayout = DockLayoutStore.reset(context)
                        },
                        onCycleBrightness = {
                            activityTick++
                            view.performNectAdaTapHaptic()
                            brightness = brightness.next()
                        },
                        onCycleSleep = {
                            activityTick++
                            view.performNectAdaTapHaptic()
                            sleepTimeout = sleepTimeout.next()
                        },
                        onToggleMaskClipboard = {
                            activityTick++
                            view.performNectAdaTapHaptic()
                            maskClipboard = !maskClipboard
                        },
                        onAction = ::fireAction,
                        onMacroTap = ::fireCustomMacro,
                        onExit = {
                            view.performNectAdaTapHaptic()
                            onHidReleaseAll()
                            onExit()
                        }
                    )
                }
            }
        }

        // Pure #000000 sleep wake-shield: absorbs the wake tap so it never fires a button underneath.
        if (isDeepSleeping) {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .background(DockOledColors.Canvas)
                    .clickable(
                        interactionSource = remember { MutableInteractionSource() },
                        indication = null
                    ) {
                        view.performNectAdaTapHaptic()
                        activityTick++
                    }
            )
        }
    }
}

@Composable
private fun LandscapeDockLayout(
    state: LinkUiState,
    dock: DockUiState,
    layout: DockLayoutConfig,
    editing: Boolean,
    clockText: String,
    activeTab: DockTab,
    brightness: DockBrightness,
    sleepTimeout: BurnInSleepTimeout,
    maskClipboard: Boolean,
    onSelectTab: (DockTab) -> Unit,
    onToggleEditing: () -> Unit,
    onUpdateLayout: (DockLayoutConfig) -> Unit,
    onResetLayout: () -> Unit,
    onCycleBrightness: () -> Unit,
    onCycleSleep: () -> Unit,
    onToggleMaskClipboard: () -> Unit,
    onAction: (DockAction) -> Unit,
    onMacroTap: (DockMacroButton) -> Unit,
    onExit: () -> Unit
) {
    val view = LocalView.current
    val sectionRects = remember { mutableStateMapOf<DockSectionId, Rect>() }
    var draggingId by remember { mutableStateOf<DockSectionId?>(null) }
    var dragOffset by remember { mutableStateOf(Offset.Zero) }
    var dropTargetId by remember { mutableStateOf<DockSectionId?>(null) }
    var bodyHeightPx by remember { mutableIntStateOf(1) }
    var topRowWidthPx by remember { mutableIntStateOf(1) }
    var bottomRowWidthPx by remember { mutableIntStateOf(1) }

    val topRow = layout.visibleLandscapeTopRow()
    val bottomRow = layout.visibleLandscapeBottomRow()
    val canHide = (topRow.size + bottomRow.size) > 1
    val currentLayout by rememberUpdatedState(layout)
    val currentOnUpdate by rememberUpdatedState(onUpdateLayout)

    Column(
        modifier = Modifier.fillMaxSize(),
        verticalArrangement = Arrangement.spacedBy(if (editing) 4.dp else 8.dp)
    ) {
        DockTopBar(
            state = state,
            clockText = clockText,
            activeTab = activeTab,
            brightness = brightness,
            sleepTimeout = sleepTimeout,
            compact = false,
            deckEditing = editing,
            onEscape = { onAction(DockAction.KEY_ESCAPE) },
            onSelectTab = onSelectTab,
            onToggleDeckEdit = onToggleEditing,
            onCycleBrightness = onCycleBrightness,
            onCycleSleep = onCycleSleep,
            onExit = onExit
        )

        if (editing) {
            DeckLayoutEditBanner(
                hiddenSections = layout.hiddenSections,
                compact = false,
                onRestoreSection = { id ->
                    view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
                    onUpdateLayout(layout.toggleVisibility(id))
                },
                onReset = onResetLayout
            )
        }

        Column(
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f)
                .onSizeChanged { bodyHeightPx = it.height.coerceAtLeast(1) }
        ) {
            @Composable
            fun renderLandscapeSlot(sectionId: DockSectionId, slotModifier: Modifier) {
                val isDragging = draggingId == sectionId
                val isDropTarget = dropTargetId == sectionId && draggingId != null && draggingId != sectionId
                MalleableSectionSlot(
                    sectionId = sectionId,
                    editing = editing,
                    isDragging = isDragging,
                    isDropTarget = isDropTarget,
                    dragOffset = if (isDragging) dragOffset else Offset.Zero,
                    canHide = canHide,
                    onHide = {
                        view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
                        onUpdateLayout(currentLayout.toggleVisibility(sectionId))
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
                            currentOnUpdate(currentLayout.swapLandscape(sectionId, target))
                        }
                        draggingId = null
                        dragOffset = Offset.Zero
                        dropTargetId = null
                    },
                    modifier = slotModifier
                ) {
                    DockSectionContent(
                        sectionId = sectionId,
                        state = state,
                        dock = dock,
                        maskClipboard = maskClipboard,
                        onToggleMaskClipboard = onToggleMaskClipboard,
                        onAction = onAction,
                        onMacroTap = onMacroTap,
                        modifier = Modifier.fillMaxSize()
                    )
                }
            }

            if (topRow.isNotEmpty()) {
                val rowWeight = if (bottomRow.isNotEmpty()) layout.landscapeRowSplit else 1f
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(rowWeight)
                        .zIndex(if (draggingId in topRow) 5f else 0f)
                        .onSizeChanged { topRowWidthPx = it.width.coerceAtLeast(1) }
                ) {
                    if (topRow.size == 1) {
                        renderLandscapeSlot(
                            topRow[0],
                            Modifier
                                .weight(1f)
                                .fillMaxHeight()
                        )
                    } else {
                        renderLandscapeSlot(
                            topRow[0],
                            Modifier
                                .weight(layout.landscapeTopColSplit)
                                .fillMaxHeight()
                        )
                        if (editing) {
                            ResizeSashVertical(
                                splitFraction = layout.landscapeTopColSplit,
                                onDragDeltaPx = { dx ->
                                    currentOnUpdate(
                                        currentLayout.resizeLandscapeTopColSplit(dx / topRowWidthPx.toFloat())
                                    )
                                }
                            )
                        } else {
                            Spacer(modifier = Modifier.width(8.dp))
                        }
                        renderLandscapeSlot(
                            topRow[1],
                            Modifier
                                .weight(1f - layout.landscapeTopColSplit)
                                .fillMaxHeight()
                        )
                    }
                }
            }

            if (topRow.isNotEmpty() && bottomRow.isNotEmpty()) {
                if (editing) {
                    ResizeSashHorizontal(
                        splitFraction = layout.landscapeRowSplit,
                        onDragDeltaPx = { dy ->
                            currentOnUpdate(
                                currentLayout.resizeLandscapeRowSplit(dy / bodyHeightPx.toFloat())
                            )
                        }
                    )
                } else {
                    Spacer(modifier = Modifier.height(8.dp))
                }
            }

            if (bottomRow.isNotEmpty()) {
                val rowWeight = if (topRow.isNotEmpty()) 1f - layout.landscapeRowSplit else 1f
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(rowWeight)
                        .zIndex(if (draggingId in bottomRow) 5f else 0f)
                        .onSizeChanged { bottomRowWidthPx = it.width.coerceAtLeast(1) }
                ) {
                    if (bottomRow.size == 1) {
                        renderLandscapeSlot(
                            bottomRow[0],
                            Modifier
                                .weight(1f)
                                .fillMaxHeight()
                        )
                    } else {
                        renderLandscapeSlot(
                            bottomRow[0],
                            Modifier
                                .weight(layout.landscapeBottomColSplit)
                                .fillMaxHeight()
                        )
                        if (editing) {
                            ResizeSashVertical(
                                splitFraction = layout.landscapeBottomColSplit,
                                onDragDeltaPx = { dx ->
                                    currentOnUpdate(
                                        currentLayout.resizeLandscapeBottomColSplit(dx / bottomRowWidthPx.toFloat())
                                    )
                                }
                            )
                        } else {
                            Spacer(modifier = Modifier.width(8.dp))
                        }
                        renderLandscapeSlot(
                            bottomRow[1],
                            Modifier
                                .weight(1f - layout.landscapeBottomColSplit)
                                .fillMaxHeight()
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun PortraitDockLayout(
    state: LinkUiState,
    dock: DockUiState,
    layout: DockLayoutConfig,
    editing: Boolean,
    clockText: String,
    activeTab: DockTab,
    brightness: DockBrightness,
    sleepTimeout: BurnInSleepTimeout,
    maskClipboard: Boolean,
    onSelectTab: (DockTab) -> Unit,
    onToggleEditing: () -> Unit,
    onUpdateLayout: (DockLayoutConfig) -> Unit,
    onResetLayout: () -> Unit,
    onCycleBrightness: () -> Unit,
    onCycleSleep: () -> Unit,
    onToggleMaskClipboard: () -> Unit,
    onAction: (DockAction) -> Unit,
    onMacroTap: (DockMacroButton) -> Unit,
    onExit: () -> Unit
) {
    val view = LocalView.current
    val sectionRects = remember { mutableStateMapOf<DockSectionId, Rect>() }
    var draggingId by remember { mutableStateOf<DockSectionId?>(null) }
    var dragOffset by remember { mutableStateOf(Offset.Zero) }
    var dropTargetId by remember { mutableStateOf<DockSectionId?>(null) }

    val visibleSections = layout.visiblePortraitSections()
    val canHide = visibleSections.size > 1
    val currentLayout by rememberUpdatedState(layout)
    val currentOnUpdate by rememberUpdatedState(onUpdateLayout)

    Column(
        modifier = Modifier.fillMaxSize(),
        verticalArrangement = Arrangement.spacedBy(if (editing) 4.dp else 8.dp)
    ) {
        DockTopBar(
            state = state,
            clockText = clockText,
            activeTab = activeTab,
            brightness = brightness,
            sleepTimeout = sleepTimeout,
            compact = true,
            deckEditing = editing,
            onEscape = { onAction(DockAction.KEY_ESCAPE) },
            onSelectTab = onSelectTab,
            onToggleDeckEdit = onToggleEditing,
            onCycleBrightness = onCycleBrightness,
            onCycleSleep = onCycleSleep,
            onExit = onExit
        )

        if (editing) {
            DeckLayoutEditBanner(
                hiddenSections = layout.hiddenSections,
                compact = true,
                onRestoreSection = { id ->
                    view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
                    onUpdateLayout(layout.toggleVisibility(id))
                },
                onReset = onResetLayout
            )
        }

        Column(
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f)
        ) {
            visibleSections.forEachIndexed { idx, sectionId ->
                val isDragging = draggingId == sectionId
                val isDropTarget = dropTargetId == sectionId && draggingId != null && draggingId != sectionId
                val weight = layout.portraitWeight(sectionId)

                MalleableSectionSlot(
                    sectionId = sectionId,
                    editing = editing,
                    isDragging = isDragging,
                    isDropTarget = isDropTarget,
                    dragOffset = if (isDragging) Offset(0f, dragOffset.y) else Offset.Zero,
                    canHide = canHide,
                    onHide = {
                        view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
                        onUpdateLayout(currentLayout.toggleVisibility(sectionId))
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
                            val liveCenterY = origin.center.y + dragOffset.y
                            val target = currentLayout.visiblePortraitSections()
                                .firstOrNull { otherId ->
                                    if (otherId == sectionId) return@firstOrNull false
                                    val rect = sectionRects[otherId] ?: return@firstOrNull false
                                    liveCenterY in rect.top..rect.bottom
                                }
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
                            currentOnUpdate(currentLayout.swapPortrait(sectionId, target))
                        }
                        draggingId = null
                        dragOffset = Offset.Zero
                        dropTargetId = null
                    },
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(weight)
                ) {
                    DockSectionContent(
                        sectionId = sectionId,
                        state = state,
                        dock = dock,
                        maskClipboard = maskClipboard,
                        onToggleMaskClipboard = onToggleMaskClipboard,
                        onAction = onAction,
                        onMacroTap = onMacroTap,
                        modifier = Modifier.fillMaxSize()
                    )
                }

                if (idx < visibleSections.lastIndex) {
                    val lowerId = visibleSections[idx + 1]
                    if (editing) {
                        val pairTotal = layout.portraitWeight(sectionId) + layout.portraitWeight(lowerId)
                        val upperFrac = layout.portraitWeight(sectionId) / pairTotal.coerceAtLeast(0.01f)
                        ResizeSashHorizontal(
                            splitFraction = upperFrac,
                            onDragDeltaPx = { dy ->
                                val upperH = sectionRects[sectionId]?.height ?: 160f
                                val lowerH = sectionRects[lowerId]?.height ?: 160f
                                val pairPx = (upperH + lowerH).coerceAtLeast(120f)
                                currentOnUpdate(
                                    currentLayout.resizePortraitPair(sectionId, lowerId, dy / pairPx)
                                )
                            }
                        )
                    } else {
                        Spacer(modifier = Modifier.height(8.dp))
                    }
                }
            }
        }
    }
}

@Composable
private fun DockSectionContent(
    sectionId: DockSectionId,
    state: LinkUiState,
    dock: DockUiState,
    maskClipboard: Boolean,
    onToggleMaskClipboard: () -> Unit,
    onAction: (DockAction) -> Unit,
    onMacroTap: (DockMacroButton) -> Unit,
    modifier: Modifier = Modifier
) {
    when (sectionId) {
        DockSectionId.MEDIA -> MediaControlCard(
            dock = dock,
            enabled = state.isLinked,
            onPrev = { onAction(DockAction.MEDIA_PREV) },
            onPlayPause = { onAction(DockAction.MEDIA_PLAY_PAUSE) },
            onNext = { onAction(DockAction.MEDIA_NEXT) },
            modifier = modifier
        )

        DockSectionId.CLIPBOARD -> ClipboardPreviewCard(
            dock = dock,
            masked = maskClipboard,
            enabled = state.isLinked,
            onToggleMask = onToggleMaskClipboard,
            onOpenHistory = { onAction(DockAction.CLIPBOARD_HISTORY) },
            modifier = modifier
        )

        DockSectionId.TOGGLES -> DockTogglesSection(
            dock = dock,
            enabled = state.isLinked,
            onAction = onAction,
            modifier = modifier
        )

        DockSectionId.MACROS -> DockCustomMacroGrid(
            macros = dock.customMacros,
            enabled = state.isLinked,
            onMacroTap = onMacroTap,
            modifier = modifier
        )
    }
}

@Composable
private fun DockTogglesSection(
    dock: DockUiState,
    enabled: Boolean,
    onAction: (DockAction) -> Unit,
    modifier: Modifier = Modifier
) {
    BoxWithConstraints(modifier = modifier) {
        val singleRow = maxWidth >= maxHeight * 1.45f
        val gap = if (singleRow) 6.dp else 8.dp
        if (singleRow) {
            Row(
                modifier = Modifier.fillMaxSize(),
                horizontalArrangement = Arrangement.spacedBy(gap)
            ) {
                DockToggleTile(
                    label = "MIC",
                    sublabel = if (dock.micEnabled) "LIVE" else "MUTE",
                    active = dock.micEnabled,
                    enabled = enabled,
                    onClick = { onAction(DockAction.TOGGLE_MIC) },
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxHeight()
                )
                DockToggleTile(
                    label = "SPK",
                    sublabel = if (dock.speakerEnabled) "LIVE" else "OFF",
                    active = dock.speakerEnabled,
                    enabled = enabled,
                    onClick = { onAction(DockAction.TOGGLE_SPEAKER) },
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxHeight()
                )
                DockToggleTile(
                    label = "CAM",
                    sublabel = if (dock.cameraEnabled) "1080P" else "OFF",
                    active = dock.cameraEnabled,
                    enabled = enabled,
                    onClick = { onAction(DockAction.TOGGLE_CAMERA) },
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxHeight()
                )
                DockToggleTile(
                    label = "TORCH",
                    sublabel = if (dock.torchEnabled) "ON" else "OFF",
                    active = dock.torchEnabled,
                    amberAccent = true,
                    enabled = enabled,
                    onClick = { onAction(DockAction.TOGGLE_TORCH) },
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxHeight()
                )
                DockToggleTile(
                    label = "LENS",
                    sublabel = lensShortLabel(dock.lens),
                    active = dock.cameraEnabled,
                    enabled = enabled,
                    onClick = { onAction(DockAction.CYCLE_LENS) },
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxHeight()
                )
            }
        } else {
            Column(
                modifier = Modifier.fillMaxSize(),
                verticalArrangement = Arrangement.spacedBy(gap)
            ) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f),
                    horizontalArrangement = Arrangement.spacedBy(gap)
                ) {
                    DockToggleTile(
                        label = "MIC",
                        sublabel = if (dock.micEnabled) "LIVE" else "MUTED",
                        active = dock.micEnabled,
                        enabled = enabled,
                        onClick = { onAction(DockAction.TOGGLE_MIC) },
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxHeight()
                    )
                    DockToggleTile(
                        label = "SPEAKER",
                        sublabel = if (dock.speakerEnabled) "LIVE" else "OFF",
                        active = dock.speakerEnabled,
                        enabled = enabled,
                        onClick = { onAction(DockAction.TOGGLE_SPEAKER) },
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxHeight()
                    )
                    DockToggleTile(
                        label = "CAMERA",
                        sublabel = if (dock.cameraEnabled) "1080P" else "OFF",
                        active = dock.cameraEnabled,
                        enabled = enabled,
                        onClick = { onAction(DockAction.TOGGLE_CAMERA) },
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxHeight()
                    )
                }
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f),
                    horizontalArrangement = Arrangement.spacedBy(gap)
                ) {
                    DockToggleTile(
                        label = "TORCH",
                        sublabel = if (dock.torchEnabled) "ON" else "OFF",
                        active = dock.torchEnabled,
                        amberAccent = true,
                        enabled = enabled,
                        onClick = { onAction(DockAction.TOGGLE_TORCH) },
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxHeight()
                    )
                    DockToggleTile(
                        label = "LENS",
                        sublabel = lensShortLabel(dock.lens),
                        active = dock.cameraEnabled,
                        enabled = enabled,
                        onClick = { onAction(DockAction.CYCLE_LENS) },
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxHeight()
                    )
                }
            }
        }
    }
}

@Composable
private fun DeckLayoutEditBanner(
    hiddenSections: Set<DockSectionId>,
    compact: Boolean,
    onRestoreSection: (DockSectionId) -> Unit,
    onReset: () -> Unit
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .border(1.dp, DockOledColors.GoldBorder)
            .background(DockOledColors.GoldSurface)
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
                text = if (hiddenSections.isEmpty()) {
                    if (compact) "DRAG CARDS · DRAG DIVIDERS" else "DRAG CARDS TO SWAP · DRAG DIVIDERS TO RESIZE"
                } else {
                    "RESTORE:"
                },
                color = DockOledColors.Gold,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.Bold,
                fontSize = 9.sp,
                letterSpacing = 0.8.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
            hiddenSections.forEach { hidden ->
                Box(
                    modifier = Modifier
                        .border(1.dp, DockOledColors.GoldBorder)
                        .background(DockOledColors.Canvas)
                        .clickable { onRestoreSection(hidden) }
                        .padding(horizontal = 6.dp, vertical = 2.dp)
                ) {
                    Text(
                        text = "+ ${hidden.label}",
                        color = DockOledColors.InkStrong,
                        fontFamily = FontFamily.Monospace,
                        fontWeight = FontWeight.Bold,
                        fontSize = 8.sp,
                        letterSpacing = 0.6.sp,
                        maxLines = 1
                    )
                }
            }
        }
        Box(
            modifier = Modifier
                .border(1.dp, DockOledColors.BorderPressed)
                .background(DockOledColors.Canvas)
                .clickable(onClick = onReset)
                .padding(horizontal = 8.dp, vertical = 3.dp)
        ) {
            Text(
                text = "RESET",
                color = DockOledColors.InkPrimary,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.Bold,
                fontSize = 9.sp,
                letterSpacing = 0.9.sp
            )
        }
    }
}

@Composable
private fun MalleableSectionSlot(
    sectionId: DockSectionId,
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
                isDragging -> DockOledColors.Gold
                isDropTarget -> DockOledColors.LiveGreen
                else -> DockOledColors.Amber
            }
            val overlayTint = when {
                isDragging -> Color(0x55141106)
                isDropTarget -> Color(0x5507140A)
                else -> Color(0x44000000)
            }
            // Intercepts inner taps & turns the entire card into a smooth drag handle while editing.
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
                                .border(1.dp, DockOledColors.BorderPressed)
                                .background(DockOledColors.Canvas)
                                .clickable(onClick = onHide)
                                .padding(horizontal = 6.dp, vertical = 1.dp)
                        ) {
                            Text(
                                text = "HIDE",
                                color = DockOledColors.InkPrimary,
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
private fun ResizeSashHorizontal(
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
                .background(if (active) DockOledColors.Gold else DockOledColors.Border)
        )
        Box(
            modifier = Modifier
                .background(DockOledColors.Canvas)
                .border(1.dp, if (active) DockOledColors.Gold else DockOledColors.Amber)
                .padding(horizontal = 10.dp, vertical = 1.dp)
        ) {
            Text(
                text = if (active) "${pct}% / ${100 - pct}%" else "━━━",
                color = if (active) DockOledColors.Gold else DockOledColors.Amber,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.Bold,
                fontSize = 8.sp,
                letterSpacing = 1.0.sp
            )
        }
    }
}

@Composable
private fun ResizeSashVertical(
    splitFraction: Float,
    onDragDeltaPx: (Float) -> Unit
) {
    var active by remember { mutableStateOf(false) }
    val curOnDrag by rememberUpdatedState(onDragDeltaPx)
    val pct = (splitFraction * 100f).toInt().coerceIn(1, 99)

    Box(
        modifier = Modifier
            .width(20.dp)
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
                .background(if (active) DockOledColors.Gold else DockOledColors.Border)
        )
        Box(
            modifier = Modifier
                .background(DockOledColors.Canvas)
                .border(1.dp, if (active) DockOledColors.Gold else DockOledColors.Amber)
                .padding(horizontal = 2.dp, vertical = 8.dp)
        ) {
            Text(
                text = if (active) "$pct" else "┃",
                color = if (active) DockOledColors.Gold else DockOledColors.Amber,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.Bold,
                fontSize = 8.sp
            )
        }
    }
}

@Composable
private fun DockCustomMacroGrid(
    macros: List<DockMacroButton>,
    enabled: Boolean,
    onMacroTap: (DockMacroButton) -> Unit,
    modifier: Modifier = Modifier
) {
    if (macros.isEmpty()) {
        Box(
            modifier = modifier
                .border(1.dp, DockOledColors.Border)
                .background(DockOledColors.Canvas)
                .padding(8.dp),
            contentAlignment = Alignment.Center
        ) {
            Text(
                text = "NO MACROS CONFIGURED",
                color = DockOledColors.InkMuted,
                fontFamily = FontFamily.Monospace,
                fontSize = 9.sp,
                letterSpacing = 1.0.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
        }
        return
    }

    BoxWithConstraints(modifier = modifier) {
        val isWide = maxWidth >= maxHeight * 1.25f
        val spacing = if (isWide) 6.dp else 8.dp
        val clamped = macros.take(8)
        val columnsPerRow = when {
            clamped.size <= 2 -> clamped.size
            clamped.size <= 4 -> if (isWide && maxWidth >= maxHeight * 2.2f) clamped.size else 2
            clamped.size <= 6 -> 3
            isWide -> 4
            else -> 2
        }
        val rows = clamped.chunked(columnsPerRow)
        val compactText = isWide && columnsPerRow >= 4

        Column(
            modifier = Modifier.fillMaxSize(),
            verticalArrangement = Arrangement.spacedBy(spacing)
        ) {
            rows.forEach { rowItems ->
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f),
                    horizontalArrangement = Arrangement.spacedBy(spacing)
                ) {
                    rowItems.forEach { macro ->
                        DockKeyTile(
                            label = macro.label,
                            hint = macro.sublabel,
                            enabled = enabled,
                            accent = macro.accent,
                            compactText = compactText,
                            onClick = { onMacroTap(macro) },
                            modifier = Modifier
                                .weight(1f)
                                .fillMaxHeight()
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun DockTopBar(
    state: LinkUiState,
    clockText: String,
    activeTab: DockTab,
    brightness: DockBrightness,
    sleepTimeout: BurnInSleepTimeout,
    compact: Boolean,
    deckEditing: Boolean,
    onEscape: () -> Unit,
    onSelectTab: (DockTab) -> Unit,
    onToggleDeckEdit: (() -> Unit)?,
    onCycleBrightness: () -> Unit,
    onCycleSleep: () -> Unit,
    onExit: () -> Unit
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .height(38.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically
    ) {
        // Left: ESC anchor + DECK/HD2 tab switcher + live status
        Row(
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            if (!compact) {
                MiniDockButton(
                    label = "ESC",
                    enabled = state.isLinked,
                    onClick = onEscape
                )
            }

            DockModeDropdown(
                activeTab = activeTab,
                compactHeight = compact,
                onSelectTab = onSelectTab
            )

            if (!compact || !deckEditing) {
                Row(
                    horizontalArrangement = Arrangement.spacedBy(5.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Canvas(modifier = Modifier.size(6.dp)) {
                        val side = size.minDimension * 0.72f
                        val topLeft = Offset((size.width - side) / 2f, (size.height - side) / 2f)
                        rotate(45f) {
                            drawRect(
                                color = if (state.isLinked) DockOledColors.LiveGreen else DockOledColors.OffDot,
                                topLeft = topLeft,
                                size = Size(side, side)
                            )
                        }
                    }
                    Text(
                        text = if (compact) {
                            clockText
                        } else {
                            "$clockText · ${state.batteryPct}%"
                        },
                        color = DockOledColors.InkPrimary,
                        fontFamily = FontFamily.Monospace,
                        fontSize = 10.sp,
                        letterSpacing = 0.9.sp,
                        maxLines = 1
                    )
                }
            }
        }

        // Right: Layout edit toggle (on DECK tab), OLED burn-in sleep timer, brightness, and Exit
        Row(
            horizontalArrangement = Arrangement.spacedBy(5.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            if ((activeTab == DockTab.DECK || activeTab == DockTab.INPUT) && onToggleDeckEdit != null) {
                MiniDockButton(
                    label = if (deckEditing) "DONE" else "EDIT",
                    enabled = true,
                    compactHeight = compact,
                    selected = deckEditing,
                    accentGold = deckEditing,
                    onClick = onToggleDeckEdit
                )
            }
            if (!compact || !deckEditing) {
                MiniDockButton(
                    label = if (compact) sleepTimeout.label else "OLED:${sleepTimeout.label}",
                    enabled = true,
                    compactHeight = compact,
                    onClick = onCycleSleep
                )
                MiniDockButton(
                    label = brightness.label,
                    enabled = true,
                    compactHeight = compact,
                    onClick = onCycleBrightness
                )
            }
            MiniDockButton(
                label = "EXIT",
                enabled = true,
                compactHeight = compact,
                onClick = onExit
            )
        }
    }
}

@Composable
private fun MediaControlCard(
    dock: DockUiState,
    enabled: Boolean,
    onPrev: () -> Unit,
    onPlayPause: () -> Unit,
    onNext: () -> Unit,
    modifier: Modifier = Modifier
) {
    Column(
        modifier = modifier
            .border(1.dp, DockOledColors.Border)
            .background(DockOledColors.Canvas)
            .padding(10.dp),
        verticalArrangement = Arrangement.SpaceBetween
    ) {
        // Now Playing header (Spotify / YouTube / YouTube Music)
        Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Row(
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Box(
                        modifier = Modifier
                            .size(6.dp)
                            .background(
                                if (dock.mediaPlaying) DockOledColors.LiveGreen else DockOledColors.OffDot
                            )
                    )
                    Text(
                        text = dock.mediaSource ?: "MEDIA",
                        color = if (dock.mediaPlaying) DockOledColors.LiveGreen else DockOledColors.InkMuted,
                        fontFamily = FontFamily.Monospace,
                        fontWeight = FontWeight.Bold,
                        fontSize = 9.sp,
                        letterSpacing = 1.2.sp
                    )
                }
                Text(
                    text = if (dock.mediaPlaying) "PLAYING" else "STANDBY",
                    color = DockOledColors.InkMuted,
                    fontFamily = FontFamily.Monospace,
                    fontSize = 9.sp,
                    letterSpacing = 1.0.sp
                )
            }

            val trackLine = buildString {
                val title = dock.mediaTitle?.takeIf { it.isNotBlank() }
                val artist = dock.mediaArtist?.takeIf { it.isNotBlank() }
                when {
                    title != null && artist != null -> {
                        append(title)
                        append(" — ")
                        append(artist)
                    }
                    title != null -> append(title)
                    artist != null -> append(artist)
                    else -> append("YOUTUBE · YT MUSIC · SPOTIFY")
                }
            }
            Text(
                text = trackLine,
                color = if (dock.mediaTitle != null) DockOledColors.InkStrong else DockOledColors.InkMuted,
                fontFamily = FontFamily.Monospace,
                fontSize = 11.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
        }

        Spacer(modifier = Modifier.height(6.dp))

        // Transport Buttons
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f),
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            DockKeyTile(
                label = "⏮",
                hint = "PREV",
                enabled = enabled,
                onClick = onPrev,
                modifier = Modifier
                    .weight(1f)
                    .fillMaxHeight()
            )
            DockKeyTile(
                label = if (dock.mediaPlaying) "⏸" else "▶",
                hint = if (dock.mediaPlaying) "PAUSE" else "PLAY",
                highlight = dock.mediaPlaying,
                enabled = enabled,
                onClick = onPlayPause,
                modifier = Modifier
                    .weight(1.35f)
                    .fillMaxHeight()
            )
            DockKeyTile(
                label = "⏭",
                hint = "NEXT",
                enabled = enabled,
                onClick = onNext,
                modifier = Modifier
                    .weight(1f)
                    .fillMaxHeight()
            )
        }
    }
}

@Composable
private fun ClipboardPreviewCard(
    dock: DockUiState,
    masked: Boolean,
    enabled: Boolean,
    onToggleMask: () -> Unit,
    onOpenHistory: () -> Unit,
    modifier: Modifier = Modifier
) {
    val kindLabel = when (dock.clipboardKind) {
        ClipboardKind.TEXT -> "TEXT"
        ClipboardKind.IMAGE -> "IMAGE"
        ClipboardKind.FILES -> "FILES"
        ClipboardKind.PROTECTED -> "LOCKED"
        ClipboardKind.EMPTY -> "EMPTY"
    }
    val isProtected = dock.clipboardKind == ClipboardKind.PROTECTED
    val displayText = when {
        !enabled -> "CONNECT PC TO VIEW CLIPBOARD"
        isProtected -> "•••••••• [PROTECTED SECRET]"
        masked -> "•••••••• [MASKED]"
        !dock.clipboardPreview.isNullOrBlank() -> dock.clipboardPreview
        else -> "NOTHING COPIED YET"
    }

    Column(
        modifier = modifier
            .border(1.dp, if (isProtected) DockOledColors.BorderAmber else DockOledColors.Border)
            .background(DockOledColors.Canvas)
            .padding(10.dp),
        verticalArrangement = Arrangement.SpaceBetween
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Row(
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Box(
                    modifier = Modifier
                        .size(6.dp)
                        .background(
                            when {
                                isProtected -> DockOledColors.Amber
                                dock.clipboardKind != ClipboardKind.EMPTY -> DockOledColors.LiveGreen
                                else -> DockOledColors.OffDot
                            }
                        )
                )
                Text(
                    text = "CLIPBOARD · $kindLabel",
                    color = DockOledColors.InkMuted,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.Bold,
                    fontSize = 9.sp,
                    letterSpacing = 1.1.sp
                )
            }

            Row(horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                MiniDockButton(
                    label = if (masked) "SHOW" else "MASK",
                    enabled = true,
                    compactHeight = true,
                    onClick = onToggleMask
                )
                MiniDockButton(
                    label = "WIN+V",
                    enabled = enabled,
                    compactHeight = true,
                    onClick = onOpenHistory
                )
            }
        }

        Box(
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f)
                .padding(top = 6.dp),
            contentAlignment = Alignment.CenterStart
        ) {
            Text(
                text = displayText,
                color = when {
                    isProtected -> DockOledColors.Amber
                    masked || dock.clipboardKind == ClipboardKind.EMPTY -> DockOledColors.InkMuted
                    else -> DockOledColors.InkStrong
                },
                fontFamily = FontFamily.Monospace,
                fontSize = 11.sp,
                lineHeight = 16.sp,
                maxLines = 3,
                overflow = TextOverflow.Ellipsis
            )
        }
    }
}

@Composable
private fun DockToggleTile(
    label: String,
    sublabel: String,
    active: Boolean,
    enabled: Boolean,
    amberAccent: Boolean = false,
    onClick: () -> Unit,
    modifier: Modifier = Modifier
) {
    val interactionSource = remember { MutableInteractionSource() }
    val pressed by interactionSource.collectIsPressedAsState()
    val (pulsing, triggerPulse) = rememberTapPulse()
    val scale by animateFloatAsState(
        targetValue = if (pressed) 0.94f else 1f,
        animationSpec = tween(durationMillis = 60),
        label = "dockToggleScale"
    )
    val lit = pressed || pulsing

    val borderColor = when {
        lit && !enabled -> DockOledColors.Amber
        lit && amberAccent -> DockOledColors.Amber
        lit && active -> DockOledColors.LiveGreen
        lit -> DockOledColors.InkStrong
        active && amberAccent -> DockOledColors.BorderAmber
        active -> DockOledColors.BorderLive
        else -> DockOledColors.Border
    }
    val bgColor = when {
        lit && !enabled -> DockOledColors.SurfaceAmber
        lit && amberAccent -> Color(0xFF281906)
        lit && active -> Color(0xFF0E2B14)
        lit -> Color(0xFF1D1D24)
        active && amberAccent -> DockOledColors.SurfaceAmber
        active -> DockOledColors.SurfaceLive
        else -> DockOledColors.Canvas
    }
    val dotColor = when {
        active && amberAccent -> DockOledColors.Amber
        active -> DockOledColors.LiveGreen
        else -> DockOledColors.OffDot
    }

    Box(
        modifier = modifier
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
            }
            .border(if (lit) 1.5.dp else 1.dp, borderColor)
            .background(bgColor)
            .clickable(
                interactionSource = interactionSource,
                indication = null,
                onClick = {
                    triggerPulse()
                    onClick()
                }
            )
            .padding(horizontal = 8.dp, vertical = 8.dp),
        contentAlignment = Alignment.Center
    ) {
        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(5.dp)
        ) {
            Box(
                modifier = Modifier
                    .size(6.dp)
                    .background(dotColor)
            )
            Text(
                text = label,
                color = if (active || lit) DockOledColors.InkStrong else DockOledColors.InkPrimary,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.Bold,
                fontSize = 11.sp,
                letterSpacing = 1.0.sp,
                maxLines = 1
            )
            Text(
                text = sublabel,
                color = if (active) dotColor else DockOledColors.InkMuted,
                fontFamily = FontFamily.Monospace,
                fontSize = 9.sp,
                letterSpacing = 0.8.sp,
                maxLines = 1
            )
        }
    }
}

@Composable
private fun DockKeyTile(
    label: String,
    hint: String,
    enabled: Boolean,
    highlight: Boolean = false,
    accent: DockMacroAccent = DockMacroAccent.NEUTRAL,
    compactText: Boolean = false,
    onClick: () -> Unit,
    modifier: Modifier = Modifier
) {
    val interactionSource = remember { MutableInteractionSource() }
    val pressed by interactionSource.collectIsPressedAsState()
    val (pulsing, triggerPulse) = rememberTapPulse()
    val scale by animateFloatAsState(
        targetValue = if (pressed) 0.94f else 1f,
        animationSpec = tween(durationMillis = 60),
        label = "dockKeyScale"
    )
    val lit = pressed || pulsing

    val effectiveAccent = if (highlight && accent == DockMacroAccent.NEUTRAL) {
        DockMacroAccent.LIVE
    } else {
        accent
    }

    val borderColor = when {
        lit && !enabled -> DockOledColors.Amber
        lit && effectiveAccent == DockMacroAccent.LIVE -> DockOledColors.LiveGreen
        lit && effectiveAccent == DockMacroAccent.AMBER -> DockOledColors.Amber
        lit && effectiveAccent == DockMacroAccent.GOLD -> DockOledColors.Gold
        lit -> DockOledColors.InkStrong
        effectiveAccent == DockMacroAccent.LIVE -> DockOledColors.BorderLive
        effectiveAccent == DockMacroAccent.AMBER -> DockOledColors.BorderAmber
        effectiveAccent == DockMacroAccent.GOLD -> DockOledColors.GoldBorder
        else -> DockOledColors.Border
    }
    val bgColor = when {
        lit && !enabled -> DockOledColors.SurfaceAmber
        lit && effectiveAccent == DockMacroAccent.LIVE -> Color(0xFF0E2B14)
        lit && effectiveAccent == DockMacroAccent.AMBER -> Color(0xFF281906)
        lit && effectiveAccent == DockMacroAccent.GOLD -> Color(0xFF26200B)
        lit -> Color(0xFF1D1D24)
        effectiveAccent == DockMacroAccent.LIVE -> DockOledColors.SurfaceLive
        effectiveAccent == DockMacroAccent.AMBER -> DockOledColors.SurfaceAmber
        effectiveAccent == DockMacroAccent.GOLD -> DockOledColors.GoldSurface
        else -> DockOledColors.Canvas
    }
    val labelColor = when {
        !enabled && !lit -> DockOledColors.InkMuted
        effectiveAccent == DockMacroAccent.GOLD -> DockOledColors.Gold
        else -> DockOledColors.InkStrong
    }
    val hintColor = when {
        !enabled && !lit -> DockOledColors.InkMuted
        effectiveAccent == DockMacroAccent.LIVE -> DockOledColors.LiveGreen
        effectiveAccent == DockMacroAccent.AMBER -> DockOledColors.Amber
        effectiveAccent == DockMacroAccent.GOLD -> DockOledColors.Gold
        else -> DockOledColors.InkMuted
    }

    Box(
        modifier = modifier
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
            }
            .border(if (lit) 1.5.dp else 1.dp, borderColor)
            .background(bgColor)
            .clickable(
                interactionSource = interactionSource,
                indication = null,
                onClick = {
                    triggerPulse()
                    onClick()
                }
            )
            .padding(horizontal = 6.dp, vertical = 4.dp),
        contentAlignment = Alignment.Center
    ) {
        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(2.dp)
        ) {
            Text(
                text = label,
                color = labelColor,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.Bold,
                fontSize = if (compactText) 10.sp else 11.sp,
                letterSpacing = if (compactText) 0.5.sp else 0.8.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
            if (hint.isNotBlank()) {
                Text(
                    text = hint,
                    color = hintColor,
                    fontFamily = FontFamily.Monospace,
                    fontSize = if (compactText) 7.5.sp else 8.sp,
                    letterSpacing = if (compactText) 0.4.sp else 0.7.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }
    }
}

@Composable
private fun DockModeDropdown(
    activeTab: DockTab,
    compactHeight: Boolean,
    onSelectTab: (DockTab) -> Unit
) {
    var expanded by remember { mutableStateOf(false) }

    val activeAccent = when (activeTab) {
        DockTab.DECK -> DockOledColors.LiveGreen
        DockTab.HD2 -> DockOledColors.Gold
        DockTab.INPUT -> DockOledColors.Cyan
        DockTab.DISPLAY -> DockOledColors.InkStrong
    }
    val activeBorder = when (activeTab) {
        DockTab.DECK -> DockOledColors.BorderLive
        DockTab.HD2 -> DockOledColors.GoldBorder
        DockTab.INPUT -> DockOledColors.CyanBorder
        DockTab.DISPLAY -> DockOledColors.BorderPressed
    }
    val activeSurface = when (activeTab) {
        DockTab.DECK -> DockOledColors.SurfaceLive
        DockTab.HD2 -> DockOledColors.GoldSurface
        DockTab.INPUT -> DockOledColors.CyanSurface
        DockTab.DISPLAY -> DockOledColors.SurfacePressed
    }

    Box {
        Row(
            modifier = Modifier
                .border(if (expanded) 1.5.dp else 1.dp, if (expanded) activeAccent else activeBorder)
                .background(activeSurface)
                .clickable { expanded = !expanded }
                .padding(
                    horizontal = if (compactHeight) 8.dp else 10.dp,
                    vertical = if (compactHeight) 3.dp else 6.dp
                ),
            horizontalArrangement = Arrangement.spacedBy(5.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Box(
                modifier = Modifier
                    .size(5.dp)
                    .background(activeAccent)
            )
            Text(
                text = "${activeTab.label} ▾",
                color = activeAccent,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.Bold,
                fontSize = if (compactHeight) 8.sp else 9.sp,
                letterSpacing = 0.8.sp,
                maxLines = 1
            )
        }

        DropdownMenu(
            expanded = expanded,
            onDismissRequest = { expanded = false },
            containerColor = DockOledColors.Canvas,
            modifier = Modifier
                .border(1.dp, DockOledColors.BorderPressed)
                .background(DockOledColors.Canvas)
        ) {
            DockTab.entries.forEach { tab ->
                val isSelected = tab == activeTab
                val tabAccent = when (tab) {
                    DockTab.DECK -> DockOledColors.LiveGreen
                    DockTab.HD2 -> DockOledColors.Gold
                    DockTab.INPUT -> DockOledColors.Cyan
                    DockTab.DISPLAY -> DockOledColors.InkStrong
                }
                val tabSurface = when (tab) {
                    DockTab.DECK -> DockOledColors.SurfaceLive
                    DockTab.HD2 -> DockOledColors.GoldSurface
                    DockTab.INPUT -> DockOledColors.CyanSurface
                    DockTab.DISPLAY -> DockOledColors.SurfacePressed
                }

                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .background(if (isSelected) tabSurface else DockOledColors.Canvas)
                        .clickable {
                            expanded = false
                            if (tab != activeTab) {
                                onSelectTab(tab)
                            }
                        }
                        .padding(horizontal = 12.dp, vertical = 9.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Box(
                        modifier = Modifier
                            .size(6.dp)
                            .background(if (isSelected) tabAccent else DockOledColors.OffDot)
                    )
                    Column(verticalArrangement = Arrangement.spacedBy(1.dp)) {
                        Text(
                            text = tab.label,
                            color = if (isSelected) tabAccent else DockOledColors.InkStrong,
                            fontFamily = FontFamily.Monospace,
                            fontWeight = FontWeight.Bold,
                            fontSize = 10.sp,
                            letterSpacing = 0.9.sp
                        )
                        Text(
                            text = tab.subtitle,
                            color = DockOledColors.InkMuted,
                            fontFamily = FontFamily.Monospace,
                            fontSize = 8.sp,
                            letterSpacing = 0.6.sp
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun MiniDockButton(
    label: String,
    enabled: Boolean,
    compactHeight: Boolean = false,
    selected: Boolean = false,
    accentGold: Boolean = false,
    onClick: () -> Unit
) {
    val interactionSource = remember { MutableInteractionSource() }
    val pressed by interactionSource.collectIsPressedAsState()
    val (pulsing, triggerPulse) = rememberTapPulse(durationMs = 150L)
    val scale by animateFloatAsState(
        targetValue = if (pressed) 0.92f else 1f,
        animationSpec = tween(durationMillis = 55),
        label = "miniDockScale"
    )
    val lit = pressed || pulsing
    val borderColor = when {
        lit && !enabled -> DockOledColors.Amber
        lit && accentGold -> DockOledColors.Gold
        lit && selected -> DockOledColors.LiveGreen
        lit -> DockOledColors.InkStrong
        accentGold -> DockOledColors.GoldBorder
        selected -> DockOledColors.BorderLive
        else -> DockOledColors.Border
    }
    val bgColor = when {
        lit && !enabled -> DockOledColors.SurfaceAmber
        lit && accentGold -> Color(0xFF26200B)
        lit && selected -> Color(0xFF0E2B14)
        lit -> Color(0xFF1D1D24)
        accentGold -> DockOledColors.GoldSurface
        selected -> DockOledColors.SurfaceLive
        else -> DockOledColors.Canvas
    }
    val inkColor = when {
        !enabled && !lit -> DockOledColors.InkMuted
        accentGold -> DockOledColors.Gold
        selected -> DockOledColors.LiveGreen
        lit -> DockOledColors.InkStrong
        else -> DockOledColors.InkPrimary
    }
    Box(
        modifier = Modifier
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
            }
            .border(if (lit) 1.5.dp else 1.dp, borderColor)
            .background(bgColor)
            .clickable(
                interactionSource = interactionSource,
                indication = null,
                onClick = {
                    triggerPulse()
                    onClick()
                }
            )
            .padding(
                horizontal = if (compactHeight) 7.dp else 9.dp,
                vertical = if (compactHeight) 3.dp else 6.dp
            ),
        contentAlignment = Alignment.Center
    ) {
        Text(
            text = label,
            color = inkColor,
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.Bold,
            fontSize = if (compactHeight) 8.sp else 9.sp,
            letterSpacing = 0.8.sp,
            maxLines = 1
        )
    }
}

private fun legacyPresetActionForId(id: String): DockAction? = when (id) {
    "preset-escape" -> DockAction.KEY_ESCAPE
    "preset-snip" -> DockAction.SCREEN_SNIP
    "preset-task-view" -> DockAction.TASK_VIEW
    "preset-emoji" -> DockAction.EMOJI_PICKER
    "preset-desktop" -> DockAction.SHOW_DESKTOP
    "preset-lock" -> DockAction.LOCK_PC
    else -> null
}

private fun lensShortLabel(lens: CameraLens): String = when (lens) {
    CameraLens.FRONT -> "FRONT"
    CameraLens.BACK_MAIN -> "MAIN"
    CameraLens.BACK_ULTRAWIDE -> "WIDE"
}

private fun formatClockNow(): String {
    return SimpleDateFormat("HH:mm", Locale.US).format(Date())
}
