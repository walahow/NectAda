package com.nectada.ui

import android.app.Activity
import android.content.pm.ActivityInfo
import android.graphics.BitmapFactory
import android.os.Build
import android.util.Base64
import android.view.Display
import android.view.HapticFeedbackConstants
import android.view.WindowManager
import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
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
import androidx.compose.foundation.layout.RowScope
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
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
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

private const val DOCK_WINDOW_BG_ARGB: Int = 0xFF0A0A0D.toInt()
private const val SECTION_EDIT_LONG_PRESS_MS: Long = 580L

private val PressedGreenSurface = Color(0xFF132A18)
private val PressedYellowSurface = Color(0xFF28200A)
private val PressedGoldSurface = Color(0xFF251F0D)
private val MEDIA_WAVEFORM_BARS = floatArrayOf(0.42f, 0.92f, 0.60f, 0.78f)

private enum class DockTab(val label: String, val subtitle: String) {
    DECK("DECK", "TOUCH BAR"),
    HD2("HD2", "STRATAGEMS"),
    INPUT("KB+PAD", "KEYBOARD + PAD"),
    DISPLAY("DISPLAY", "EXTENDED SCREEN")
}

/**
 * Landscape architectural OLED Dock Mode:
 * - Softened eye-friendly charcoal palette (`DockDarkColors`) with HYDE overflowing frames & Bayer dither
 * - Always-stay wake lock (`FLAG_KEEP_SCREEN_ON`) following system brightness + subtle 8-point orbital pixel drift
 * - Live SMTC Media control with album/video artwork thumbnail
 * - Live Windows Clipboard preview (text + copied image preview, privacy mask & secret protection)
 * - 2-row Audio / Camera I/O hardware controls + customizable Quick Macros (long-press any card to rearrange)
 * - Helldivers 2 Stratagem Grid + Arrow Pad mode, KB+Pad HID mode, and Brand Green Extended Display mode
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
    @Suppress("UNUSED_PARAMETER") onInputText: (String) -> Unit,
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
    var inputTuningOpen by remember { mutableStateOf(false) }
    var hd2UseArrows by remember { mutableStateOf(Hd2LoadoutStore.loadUseArrows(context)) }
    var hd2ManualMode by remember { mutableStateOf(false) }
    var hd2LoadoutIds by remember { mutableStateOf(Hd2LoadoutStore.loadLoadoutIds(context)) }
    val hd2Loadout = remember(hd2LoadoutIds) { Hd2StratagemCatalog.resolveLoadout(hd2LoadoutIds) }
    var hd2Editing by remember { mutableStateOf(false) }
    var hd2ActiveStratagem by remember { mutableStateOf<Hd2StratagemDef?>(null) }
    var hd2TransmitTick by remember { mutableIntStateOf(0) }
    var maskClipboard by remember { mutableStateOf(false) }

    LaunchedEffect(hd2TransmitTick) {
        val strat = hd2ActiveStratagem ?: return@LaunchedEffect
        delay(strat.transmitDurationMs)
        hd2ActiveStratagem = null
    }

    val isLiveDisplayStreaming = activeTab == DockTab.DISPLAY && state.isLinked && state.display.active

    // Subtle passive 8-point orbital pixel drift (±5 dp every 45 s) when not streaming Display.
    var driftIndex by remember { mutableIntStateOf(0) }
    LaunchedEffect(isLiveDisplayStreaming) {
        if (isLiveDisplayStreaming) return@LaunchedEffect
        while (true) {
            delay(45_000L)
            driftIndex = (driftIndex + 1) % 8
        }
    }
    val driftOffsets = remember {
        listOf(
            0f to 0f,
            3.5f to 2f,
            5f to 0f,
            3.5f to -2f,
            0f to -3.5f,
            -3.5f to -2f,
            -5f to 0f,
            -3.5f to 2f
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

    // Always follow phone's system brightness and tune refresh rate per active mode:
    // - KB+PAD: user-selected touchpad Hz (60/90/120/MAX)
    // - Live Extended Display: 60 Hz match
    // - Static Deck / HD2 / Display standby: minimum refresh rate for battery efficiency
    LaunchedEffect(activity, isLiveDisplayStreaming, activeTab, inputConfig.touchpadHz) {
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
            screenBrightness = WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE
            if (targetMode != null) {
                preferredDisplayModeId = targetMode.modeId
                preferredRefreshRate = targetMode.refreshRate
            }
        }
    }

    // Immersive landscape-only window setup + clean teardown on exit.
    DisposableEffect(activity, view) {
        val window = activity?.window
        val prevOrientation =
            activity?.requestedOrientation ?: ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
        activity?.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        val prevBrightness =
            window?.attributes?.screenBrightness ?: WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE
        val prevDisplayModeId = window?.attributes?.preferredDisplayModeId ?: 0
        val prevRefreshRate = window?.attributes?.preferredRefreshRate ?: 0f
        val prevDecorBackground = window?.decorView?.background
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
            window.decorView.setBackgroundColor(DOCK_WINDOW_BG_ARGB)
            @Suppress("DEPRECATION")
            window.navigationBarColor = DOCK_WINDOW_BG_ARGB
            @Suppress("DEPRECATION")
            window.statusBarColor = DOCK_WINDOW_BG_ARGB
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                window.isNavigationBarContrastEnforced = false
                window.isStatusBarContrastEnforced = false
            }
            window.attributes = window.attributes.apply {
                screenBrightness = WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE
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
                window.decorView.background = prevDecorBackground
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
        when {
            inputTuningOpen -> inputTuningOpen = false
            inputEditing -> inputEditing = false
            deckEditing -> deckEditing = false
            hd2Editing -> hd2Editing = false
            activeTab == DockTab.HD2 && hd2ManualMode -> {
                onHidReleaseAll()
                hd2ManualMode = false
            }
            else -> {
                onHidReleaseAll()
                onExit()
            }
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
        view.performNectAdaTapHaptic()
        if ((activeTab == DockTab.INPUT || activeTab == DockTab.HD2) && next != activeTab) {
            onHidReleaseAll()
        }
        hd2Editing = false
        deckEditing = false
        inputEditing = false
        inputTuningOpen = false
        activeTab = next
    }

    fun fireAction(action: DockAction) {
        if (!state.isLinked) {
            view.performNectAdaRejectHaptic()
            return
        }
        view.performNectAdaTapHaptic()
        onDockAction(action)
    }

    fun fireCustomMacro(button: DockMacroButton) {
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

    fun exitDock() {
        view.performNectAdaTapHaptic()
        onHidReleaseAll()
        onExit()
    }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(DockDarkColors.Canvas)
    ) {
        Box(
            modifier = Modifier
                .fillMaxSize()
                .then(
                    if (isLiveDisplayStreaming) {
                        Modifier
                    } else {
                        Modifier
                            .displayCutoutPadding()
                            .padding(horizontal = 14.dp, vertical = 10.dp)
                            .offset { IntOffset(driftX.dp.roundToPx(), driftY.dp.roundToPx()) }
                    }
                )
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
                                editing = hd2Editing,
                                onSelectTab = ::selectTab,
                                onDoneEditing = {
                                    view.performNectAdaConfirmHaptic()
                                    hd2Editing = false
                                },
                                onExit = ::exitDock,
                                extraControls = {
                                    MiniDockButton(
                                        label = "ARROW PAD",
                                        enabled = true,
                                        selected = hd2ManualMode,
                                        accentGold = hd2ManualMode,
                                        onClick = {
                                            view.performNectAdaTapHaptic()
                                            if (hd2ManualMode) {
                                                onHidReleaseAll()
                                            }
                                            hd2Editing = false
                                            hd2ManualMode = !hd2ManualMode
                                        }
                                    )
                                    MiniDockButton(
                                        label = if (hd2UseArrows) "ARROWS" else "WASD",
                                        enabled = true,
                                        onClick = {
                                            view.performNectAdaTapHaptic()
                                            val next = !hd2UseArrows
                                            hd2UseArrows = next
                                            Hd2LoadoutStore.saveUseArrows(context, next)
                                        }
                                    )
                                    MiniDockButton(
                                        label = "CHANGE STRATAGEM",
                                        enabled = true,
                                        selected = hd2Editing,
                                        accentGold = hd2Editing,
                                        onClick = {
                                            view.performNectAdaTapHaptic()
                                            if (hd2ManualMode) {
                                                onHidReleaseAll()
                                                hd2ManualMode = false
                                            }
                                            hd2Editing = !hd2Editing
                                        }
                                    )
                                }
                            )
                        },
                        loadout = hd2Loadout,
                        useArrows = hd2UseArrows,
                        manualPadMode = hd2ManualMode,
                        activeStratagemId = hd2ActiveStratagem?.id,
                        editing = hd2Editing,
                        onCloseEditor = {
                            view.performNectAdaConfirmHaptic()
                            hd2Editing = false
                        },
                        onSaveLoadoutIds = { ids ->
                            hd2LoadoutIds = ids
                            Hd2LoadoutStore.saveLoadoutIds(context, ids)
                        },
                        onFireStratagem = { strat ->
                            if (!state.isLinked) {
                                view.performNectAdaRejectHaptic()
                                return@Hd2StratagemDeckSection
                            }
                            view.performNectAdaConfirmHaptic()
                            hd2ActiveStratagem = strat
                            hd2TransmitTick++
                            onRunStratagem(strat.sequence, hd2UseArrows)
                        },
                        onHidKey = onHidKey,
                        onHidReleaseAll = onHidReleaseAll,
                        onActivity = {}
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
                                editing = inputEditing,
                                onSelectTab = ::selectTab,
                                onDoneEditing = {
                                    view.performNectAdaConfirmHaptic()
                                    inputEditing = false
                                },
                                onExit = ::exitDock,
                                extraControls = {
                                    MiniDockButton(
                                        label = if (inputTuningOpen) "TUNE*" else "TUNE",
                                        enabled = true,
                                        selected = inputTuningOpen,
                                        accentGold = inputTuningOpen,
                                        onClick = {
                                            view.performNectAdaTapHaptic()
                                            if (!inputTuningOpen) {
                                                inputEditing = false
                                            }
                                            inputTuningOpen = !inputTuningOpen
                                        }
                                    )
                                }
                            )
                        },
                        config = inputConfig,
                        editing = inputEditing,
                        tuningOpen = inputTuningOpen,
                        onEnterEditing = {
                            view.performNectAdaConfirmHaptic()
                            inputTuningOpen = false
                            inputEditing = true
                        },
                        onUpdateConfig = ::updateInputConfig,
                        onResetLayout = {
                            inputConfig = InputPadPrefsStore.resetLayout(context, inputConfig)
                        },
                        onActivity = {},
                        onHidMouseMove = onHidMouseMove,
                        onHidMouseButton = onHidMouseButton,
                        onHidMouseWheel = onHidMouseWheel,
                        onHidKey = onHidKey,
                        onHidReleaseAll = onHidReleaseAll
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
                                editing = false,
                                onSelectTab = ::selectTab,
                                onExit = ::exitDock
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
                        onExit = ::exitDock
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
                        maskClipboard = maskClipboard,
                        onSelectTab = ::selectTab,
                        onEnterEditing = {
                            view.performNectAdaConfirmHaptic()
                            deckEditing = true
                        },
                        onDoneEditing = {
                            view.performNectAdaConfirmHaptic()
                            deckEditing = false
                        },
                        onUpdateLayout = ::updateDeckLayout,
                        onResetLayout = {
                            view.performNectAdaConfirmHaptic()
                            deckLayout = DockLayoutStore.reset(context)
                        },
                        onToggleMaskClipboard = {
                            view.performNectAdaTapHaptic()
                            maskClipboard = !maskClipboard
                        },
                        onAction = ::fireAction,
                        onMacroTap = ::fireCustomMacro,
                        onExit = ::exitDock
                    )
                }
            }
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
    maskClipboard: Boolean,
    onSelectTab: (DockTab) -> Unit,
    onEnterEditing: () -> Unit,
    onDoneEditing: () -> Unit,
    onUpdateLayout: (DockLayoutConfig) -> Unit,
    onResetLayout: () -> Unit,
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
        verticalArrangement = Arrangement.spacedBy(if (editing) 6.dp else 10.dp)
    ) {
        DockTopBar(
            state = state,
            clockText = clockText,
            activeTab = activeTab,
            editing = editing,
            onSelectTab = onSelectTab,
            onDoneEditing = onDoneEditing,
            onExit = onExit
        )

        if (editing) {
            DeckLayoutEditBanner(
                hiddenSections = layout.hiddenSections,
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
                    onEnterEditing = onEnterEditing,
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
                            Spacer(modifier = Modifier.width(10.dp))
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
                    Spacer(modifier = Modifier.height(10.dp))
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
                            Spacer(modifier = Modifier.width(10.dp))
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
private fun DeckSectionHeader(
    title: String,
    accentColor: Color,
    trailing: @Composable RowScope.() -> Unit = {}
) {
    Column(modifier = Modifier.fillMaxWidth()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .background(DockDarkColors.CardHeader)
                .padding(horizontal = 9.dp, vertical = 4.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Row(
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Box(
                    modifier = Modifier
                        .width(2.5.dp)
                        .height(10.dp)
                        .background(accentColor)
                )
                Text(
                    text = title,
                    color = DockDarkColors.InkStrong,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.ExtraBold,
                    fontSize = 9.5.sp,
                    letterSpacing = 1.1.sp,
                    maxLines = 1
                )
            }
            Row(
                horizontalArrangement = Arrangement.spacedBy(5.dp),
                verticalAlignment = Alignment.CenterVertically,
                content = trailing
            )
        }
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .height(1.dp)
                .background(DockDarkColors.BorderSubtle)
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
    val anyActive = dock.micEnabled || dock.speakerEnabled || dock.cameraEnabled || dock.torchEnabled
    val activeCount = listOf(
        dock.micEnabled,
        dock.speakerEnabled,
        dock.cameraEnabled,
        dock.torchEnabled
    ).count { it }

    OledDraftingFrame(
        modifier = modifier,
        backgroundColor = DockDarkColors.CardSurface,
        borderColor = if (anyActive) DockDarkColors.LiveBorder else DockDarkColors.Border,
        overflowColor = if (anyActive) DockDarkColors.LiveGreen.copy(alpha = 0.62f) else DockDarkColors.OverflowLine,
        longOverflow = 6.dp,
        shortOverflow = 3.dp
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .bayerDither(
                    dotColor = if (anyActive) DockDarkColors.LiveGreen else DockDarkColors.InkMuted,
                    alpha = 0.08f,
                    pixelSizeDp = 2.dp,
                    fade = DitherFade.BOTTOM_RIGHT
                )
        ) {
            DeckSectionHeader(
                title = "I/O CONTROLS",
                accentColor = if (anyActive) DockDarkColors.LiveGreen else DockDarkColors.OffDot
            ) {
                Text(
                    text = if (activeCount > 0) "$activeCount ACTIVE" else "AUDIO · CAM",
                    color = if (activeCount > 0) DockDarkColors.LiveGreen else DockDarkColors.InkMuted,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.Bold,
                    fontSize = 8.sp,
                    letterSpacing = 0.8.sp,
                    maxLines = 1
                )
            }

            // Always 2 parallel horizontal rows: Row 1 (Audio), Row 2 (Camera)
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f)
                    .padding(7.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f),
                    horizontalArrangement = Arrangement.spacedBy(6.dp)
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
                }
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f),
                    horizontalArrangement = Arrangement.spacedBy(6.dp)
                ) {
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
                        yellowAccent = true,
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
    onRestoreSection: (DockSectionId) -> Unit,
    onReset: () -> Unit
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .border(1.dp, DockDarkColors.GoldBorder)
            .background(DockDarkColors.GoldSurface)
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
                    "DRAG CARDS TO SWAP · DRAG DIVIDERS TO RESIZE · TAP DONE TO SAVE"
                } else {
                    "RESTORE:"
                },
                color = DockDarkColors.Gold,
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
                        .border(1.dp, DockDarkColors.GoldBorder)
                        .background(DockDarkColors.CardSurface)
                        .clickable { onRestoreSection(hidden) }
                        .padding(horizontal = 6.dp, vertical = 2.dp)
                ) {
                    Text(
                        text = "+ ${hidden.label}",
                        color = DockDarkColors.InkStrong,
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
                .border(1.dp, DockDarkColors.OverflowLine)
                .background(DockDarkColors.CardSurface)
                .clickable(onClick = onReset)
                .padding(horizontal = 8.dp, vertical = 3.dp)
        ) {
            Text(
                text = "RESET",
                color = DockDarkColors.InkPrimary,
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
    onEnterEditing: () -> Unit,
    onHide: () -> Unit,
    onBoundsChanged: (Rect) -> Unit,
    onDragStart: () -> Unit,
    onDragDelta: (Offset) -> Unit,
    onDragFinish: () -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit
) {
    val curEditing by rememberUpdatedState(editing)
    val curOnEnterEditing by rememberUpdatedState(onEnterEditing)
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
            // Non-blocking long-press watcher: never consumes normal taps, but triggers edit mode
            // after ~580 ms stationary hold and consumes the subsequent lift so inner buttons do not fire.
            .pointerInput(sectionId) {
                val touchSlop = viewConfiguration.touchSlop
                awaitPointerEventScope {
                    while (true) {
                        val downEvent = awaitPointerEvent(PointerEventPass.Initial)
                        if (curEditing) continue
                        val down = downEvent.changes.firstOrNull { it.pressed && !it.previousPressed }
                            ?: continue
                        val pointerId = down.id
                        val startPos = down.position
                        var aborted = false

                        val finishedBeforeTimeout = withTimeoutOrNull(SECTION_EDIT_LONG_PRESS_MS) {
                            while (true) {
                                val ev = awaitPointerEvent(PointerEventPass.Initial)
                                val change = ev.changes.firstOrNull { it.id == pointerId }
                                if (change == null || !change.pressed || curEditing) {
                                    aborted = true
                                    break
                                }
                                if (ev.changes.count { it.pressed } > 1) {
                                    aborted = true
                                    break
                                }
                                if ((change.position - startPos).getDistance() > touchSlop) {
                                    aborted = true
                                    break
                                }
                            }
                        }

                        if (finishedBeforeTimeout == null && !aborted && !curEditing) {
                            curOnEnterEditing()
                            while (true) {
                                val ev = awaitPointerEvent(PointerEventPass.Initial)
                                ev.changes.forEach { it.consume() }
                                if (ev.changes.none { it.pressed }) {
                                    break
                                }
                            }
                        }
                    }
                }
            }
    ) {
        content()

        if (editing) {
            val frameColor = when {
                isDragging -> DockDarkColors.Gold
                isDropTarget -> DockDarkColors.LiveGreen
                else -> DockDarkColors.Yellow
            }
            val overlayTint = when {
                isDragging -> DockDarkColors.GoldSurface.copy(alpha = 0.56f)
                isDropTarget -> DockDarkColors.LiveSurface.copy(alpha = 0.62f)
                else -> DockDarkColors.Canvas.copy(alpha = 0.44f)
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
                        .background(DockDarkColors.Canvas.copy(alpha = 0.88f))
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
                                .border(1.dp, DockDarkColors.OverflowLine)
                                .background(DockDarkColors.CardSurface)
                                .clickable(onClick = onHide)
                                .padding(horizontal = 6.dp, vertical = 1.dp)
                        ) {
                            Text(
                                text = "HIDE",
                                color = DockDarkColors.InkPrimary,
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
                .background(if (active) DockDarkColors.Gold else DockDarkColors.Border)
        )
        Box(
            modifier = Modifier
                .background(DockDarkColors.Canvas)
                .border(1.dp, if (active) DockDarkColors.Gold else DockDarkColors.YellowBorder)
                .padding(horizontal = 10.dp, vertical = 1.dp)
        ) {
            Text(
                text = if (active) "${pct}% / ${100 - pct}%" else "━━━",
                color = if (active) DockDarkColors.Gold else DockDarkColors.Yellow,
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
                .background(if (active) DockDarkColors.Gold else DockDarkColors.Border)
        )
        Box(
            modifier = Modifier
                .background(DockDarkColors.Canvas)
                .border(1.dp, if (active) DockDarkColors.Gold else DockDarkColors.YellowBorder)
                .padding(horizontal = 2.dp, vertical = 8.dp)
        ) {
            Text(
                text = if (active) "$pct" else "┃",
                color = if (active) DockDarkColors.Gold else DockDarkColors.Yellow,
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
    val clamped = macros.take(8)

    OledDraftingFrame(
        modifier = modifier,
        backgroundColor = DockDarkColors.CardSurface,
        borderColor = DockDarkColors.Border,
        overflowColor = DockDarkColors.Gold.copy(alpha = 0.52f),
        longOverflow = 6.dp,
        shortOverflow = 3.dp
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .bayerDither(
                    dotColor = DockDarkColors.Gold,
                    alpha = 0.08f,
                    pixelSizeDp = 2.dp,
                    fade = DitherFade.BOTTOM_RIGHT
                )
        ) {
            DeckSectionHeader(
                title = "QUICK MACROS",
                accentColor = DockDarkColors.Gold
            ) {
                Text(
                    text = "${clamped.size} KEYS",
                    color = DockDarkColors.InkMuted,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.Bold,
                    fontSize = 8.sp,
                    letterSpacing = 0.8.sp,
                    maxLines = 1
                )
            }

            if (clamped.isEmpty()) {
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f)
                        .padding(10.dp),
                    contentAlignment = Alignment.Center
                ) {
                    Text(
                        text = "NO MACROS CONFIGURED",
                        color = DockDarkColors.InkMuted,
                        fontFamily = FontFamily.Monospace,
                        fontSize = 9.sp,
                        letterSpacing = 1.0.sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
            } else {
                BoxWithConstraints(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f)
                        .padding(7.dp)
                ) {
                    val isWide = maxWidth >= maxHeight * 1.25f
                    val spacing = if (isWide) 6.dp else 7.dp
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
        }
    }
}

@Composable
private fun DockTopBar(
    state: LinkUiState,
    clockText: String,
    activeTab: DockTab,
    editing: Boolean,
    onSelectTab: (DockTab) -> Unit,
    onDoneEditing: (() -> Unit)? = null,
    onExit: () -> Unit,
    extraControls: @Composable RowScope.() -> Unit = {}
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .height(36.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically
    ) {
        // Left: Mode dropdown + mode-specific controls
        Row(
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            DockModeDropdown(
                activeTab = activeTab,
                compactHeight = false,
                onSelectTab = onSelectTab
            )
            extraControls()
        }

        // Right: NectAda link icon + clock/battery + DONE (when editing) or EXIT
        Row(
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            NectAdaLinkIcon(
                pcActive = state.isLinked,
                phoneActive = true,
                linked = state.isLinked,
                width = 28.dp,
                height = 18.dp,
                darkBackground = true
            )
            Text(
                text = "$clockText · ${state.batteryPct}%",
                color = DockDarkColors.InkPrimary,
                fontFamily = FontFamily.Monospace,
                fontSize = 10.sp,
                letterSpacing = 0.8.sp,
                maxLines = 1
            )
            if (editing && onDoneEditing != null) {
                MiniDockButton(
                    label = "DONE",
                    enabled = true,
                    selected = true,
                    accentGold = true,
                    onClick = onDoneEditing
                )
            } else {
                MiniDockButton(
                    label = "EXIT",
                    enabled = true,
                    onClick = onExit
                )
            }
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
    val thumbnailBitmap = remember(dock.mediaThumbnailB64) {
        decodeBase64ImageBitmap(dock.mediaThumbnailB64)
    }
    val title = dock.mediaTitle?.takeIf { it.isNotBlank() }
    val artist = dock.mediaArtist?.takeIf { it.isNotBlank() }

    OledDraftingFrame(
        modifier = modifier,
        backgroundColor = DockDarkColors.CardSurface,
        borderColor = if (dock.mediaPlaying) DockDarkColors.LiveBorder else DockDarkColors.Border,
        overflowColor = if (dock.mediaPlaying) DockDarkColors.LiveGreen.copy(alpha = 0.65f) else DockDarkColors.OverflowLine,
        longOverflow = 6.dp,
        shortOverflow = 3.dp
    ) {
        BoxWithConstraints(
            modifier = Modifier
                .fillMaxSize()
                .bayerDither(
                    dotColor = if (dock.mediaPlaying) DockDarkColors.LiveGreen else DockDarkColors.InkMuted,
                    alpha = if (dock.mediaPlaying) 0.10f else 0.07f,
                    pixelSizeDp = 2.dp,
                    fade = DitherFade.BOTTOM_RIGHT
                )
                .padding(horizontal = 10.dp, vertical = 9.dp)
        ) {
            val compactCard = maxHeight < 104.dp
            val artSize = if (compactCard) 38.dp else 48.dp

            Column(
                modifier = Modifier.fillMaxSize(),
                verticalArrangement = Arrangement.SpaceBetween
            ) {
                // Top Row: Framed Album/Video Artwork Thumbnail + Track Title & Artist
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Box(
                        modifier = Modifier
                            .size(artSize)
                            .border(
                                1.dp,
                                if (dock.mediaPlaying) DockDarkColors.LiveBorder else DockDarkColors.Border
                            )
                            .background(DockDarkColors.Canvas),
                        contentAlignment = Alignment.Center
                    ) {
                        if (thumbnailBitmap != null) {
                            Image(
                                bitmap = thumbnailBitmap,
                                contentDescription = "Now playing artwork",
                                contentScale = ContentScale.Crop,
                                modifier = Modifier.fillMaxSize()
                            )
                        } else {
                            Box(
                                modifier = Modifier
                                    .fillMaxSize()
                                    .bayerDither(
                                        dotColor = if (dock.mediaPlaying) DockDarkColors.LiveGreen else DockDarkColors.InkMuted,
                                        alpha = 0.16f,
                                        pixelSizeDp = 2.dp,
                                        fade = DitherFade.NONE
                                    ),
                                contentAlignment = Alignment.Center
                            ) {
                                MediaWaveformGlyph(
                                    active = dock.mediaPlaying,
                                    modifier = Modifier.size(width = 20.dp, height = 16.dp)
                                )
                            }
                        }
                    }

                    Column(
                        modifier = Modifier.weight(1f),
                        verticalArrangement = Arrangement.spacedBy(3.dp)
                    ) {
                        if (title != null || artist != null) {
                            Text(
                                text = title ?: artist.orEmpty(),
                                color = DockDarkColors.InkStrong,
                                fontFamily = FontFamily.SansSerif,
                                fontWeight = FontWeight.Bold,
                                fontSize = if (compactCard) 11.5.sp else 12.5.sp,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                            if (title != null && artist != null) {
                                Text(
                                    text = artist,
                                    color = DockDarkColors.InkPrimary,
                                    fontFamily = FontFamily.Monospace,
                                    fontSize = 10.sp,
                                    letterSpacing = 0.3.sp,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis
                                )
                            }
                        } else {
                            Text(
                                text = "NOTHING PLAYING",
                                color = DockDarkColors.InkMuted,
                                fontFamily = FontFamily.Monospace,
                                fontWeight = FontWeight.Medium,
                                fontSize = 10.sp,
                                letterSpacing = 0.9.sp,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                            Box(
                                modifier = Modifier
                                    .width(24.dp)
                                    .height(1.dp)
                                    .background(DockDarkColors.InkDim)
                            )
                        }
                    }
                }

                Spacer(modifier = Modifier.height(if (compactCard) 6.dp else 8.dp))

                // Bottom Row: Tactile Transport Controls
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
    }
}

@Composable
private fun MediaWaveformGlyph(
    active: Boolean,
    modifier: Modifier = Modifier
) {
    val barColor = if (active) DockDarkColors.LiveGreen else DockDarkColors.InkMuted
    Canvas(modifier = modifier) {
        val count = MEDIA_WAVEFORM_BARS.size
        val barWidth = size.width / (count * 2f - 1f)
        for (i in 0 until count) {
            val h = size.height * MEDIA_WAVEFORM_BARS[i]
            val x = i * barWidth * 2f
            drawRect(
                color = barColor,
                topLeft = Offset(x, size.height - h),
                size = Size(barWidth, h)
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
    val clipboardBitmap = remember(dock.clipboardImageB64) {
        decodeBase64ImageBitmap(dock.clipboardImageB64)
    }

    val kindLabel = when (dock.clipboardKind) {
        ClipboardKind.TEXT -> "TEXT"
        ClipboardKind.IMAGE -> "IMAGE"
        ClipboardKind.FILES -> "FILES"
        ClipboardKind.PROTECTED -> "LOCKED"
        ClipboardKind.EMPTY -> "EMPTY"
    }
    val isProtected = dock.clipboardKind == ClipboardKind.PROTECTED
    val hasContent = dock.clipboardKind != ClipboardKind.EMPTY
    val showImage = enabled &&
        !masked &&
        !isProtected &&
        dock.clipboardKind == ClipboardKind.IMAGE &&
        clipboardBitmap != null

    val accentColor = when {
        isProtected -> DockDarkColors.Yellow
        hasContent -> DockDarkColors.Cyan
        else -> DockDarkColors.OffDot
    }

    val displayText = when {
        !enabled -> "CONNECT PC TO VIEW CLIPBOARD"
        isProtected -> "•••••••• [PROTECTED SECRET]"
        masked -> "•••••••• [MASKED]"
        !dock.clipboardPreview.isNullOrBlank() -> dock.clipboardPreview
        dock.clipboardKind == ClipboardKind.IMAGE -> "[IMAGE IN CLIPBOARD]"
        else -> "NOTHING COPIED YET"
    }

    OledDraftingFrame(
        modifier = modifier,
        backgroundColor = DockDarkColors.CardSurface,
        borderColor = when {
            isProtected -> DockDarkColors.YellowBorder
            hasContent -> DockDarkColors.CyanBorder
            else -> DockDarkColors.Border
        },
        overflowColor = when {
            isProtected -> DockDarkColors.Yellow.copy(alpha = 0.65f)
            hasContent -> DockDarkColors.Cyan.copy(alpha = 0.55f)
            else -> DockDarkColors.OverflowLine
        },
        longOverflow = 6.dp,
        shortOverflow = 3.dp
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .bayerDither(
                    dotColor = if (isProtected) DockDarkColors.Yellow else DockDarkColors.Cyan,
                    alpha = 0.08f,
                    pixelSizeDp = 2.dp,
                    fade = DitherFade.BOTTOM_RIGHT
                )
        ) {
            // Architectural Header Bar with Kind Chip + Mask / Win+V Controls
            Column(modifier = Modifier.fillMaxWidth()) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .background(DockDarkColors.CardHeader)
                        .padding(horizontal = 9.dp, vertical = 4.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Box(
                            modifier = Modifier
                                .width(2.5.dp)
                                .height(10.dp)
                                .background(accentColor)
                        )
                        Text(
                            text = "CLIPBOARD",
                            color = DockDarkColors.InkStrong,
                            fontFamily = FontFamily.Monospace,
                            fontWeight = FontWeight.ExtraBold,
                            fontSize = 9.5.sp,
                            letterSpacing = 1.1.sp,
                            maxLines = 1
                        )
                        Box(
                            modifier = Modifier
                                .border(
                                    1.dp,
                                    when {
                                        isProtected -> DockDarkColors.YellowBorder
                                        hasContent -> DockDarkColors.CyanBorder
                                        else -> DockDarkColors.Border
                                    }
                                )
                                .background(
                                    when {
                                        isProtected -> DockDarkColors.YellowSurface
                                        hasContent -> DockDarkColors.CyanSurface
                                        else -> DockDarkColors.Canvas
                                    }
                                )
                                .padding(horizontal = 5.dp, vertical = 1.dp)
                        ) {
                            Text(
                                text = kindLabel,
                                color = when {
                                    isProtected -> DockDarkColors.Yellow
                                    hasContent -> DockDarkColors.Cyan
                                    else -> DockDarkColors.InkMuted
                                },
                                fontFamily = FontFamily.Monospace,
                                fontWeight = FontWeight.Bold,
                                fontSize = 7.5.sp,
                                letterSpacing = 0.7.sp,
                                maxLines = 1
                            )
                        }
                    }

                    Row(
                        horizontalArrangement = Arrangement.spacedBy(5.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        MiniDockButton(
                            label = if (masked) "SHOW" else "MASK",
                            enabled = true,
                            compactHeight = true,
                            selected = masked,
                            accentGold = masked,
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
                        .height(1.dp)
                        .background(DockDarkColors.BorderSubtle)
                )
            }

            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f)
                    .padding(horizontal = 9.dp, vertical = 7.dp),
                contentAlignment = if (showImage) Alignment.Center else Alignment.CenterStart
            ) {
                if (showImage) {
                    Image(
                        bitmap = clipboardBitmap!!,
                        contentDescription = "Copied image",
                        contentScale = ContentScale.Fit,
                        modifier = Modifier
                            .fillMaxSize()
                            .border(1.dp, DockDarkColors.Border)
                            .background(DockDarkColors.Canvas)
                    )
                } else {
                    Text(
                        text = displayText,
                        color = when {
                            isProtected -> DockDarkColors.Yellow
                            masked || !enabled || !hasContent -> DockDarkColors.InkMuted
                            dock.clipboardKind == ClipboardKind.IMAGE -> DockDarkColors.Cyan
                            else -> DockDarkColors.InkStrong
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
    }
}

@Composable
private fun DockToggleTile(
    label: String,
    sublabel: String,
    active: Boolean,
    enabled: Boolean,
    yellowAccent: Boolean = false,
    onClick: () -> Unit,
    modifier: Modifier = Modifier
) {
    val interactionSource = remember { MutableInteractionSource() }
    val pressed by interactionSource.collectIsPressedAsState()
    val (pulsing, triggerPulse) = rememberTapPulse()
    val scale by animateFloatAsState(
        targetValue = if (pressed) 0.95f else 1f,
        animationSpec = tween(durationMillis = 60),
        label = "dockToggleScale"
    )
    val lit = pressed || pulsing

    val borderColor = when {
        lit && !enabled -> DockDarkColors.Yellow
        lit && yellowAccent -> DockDarkColors.Yellow
        lit && active -> DockDarkColors.LiveGreen
        lit -> DockDarkColors.InkStrong
        active && yellowAccent -> DockDarkColors.YellowBorder
        active -> DockDarkColors.LiveBorder
        else -> DockDarkColors.Border
    }
    val bgColor = when {
        lit && !enabled -> PressedYellowSurface
        lit && yellowAccent -> PressedYellowSurface
        lit && active -> PressedGreenSurface
        lit -> DockDarkColors.SurfacePressed
        active && yellowAccent -> DockDarkColors.YellowSurface
        active -> DockDarkColors.LiveSurface
        else -> DockDarkColors.Canvas
    }
    val dotColor = when {
        active && yellowAccent -> DockDarkColors.Yellow
        active -> DockDarkColors.LiveGreen
        else -> DockDarkColors.OffDot
    }

    BoxWithConstraints(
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
            .padding(horizontal = 8.dp, vertical = 4.dp),
        contentAlignment = Alignment.Center
    ) {
        if (maxWidth >= 96.dp) {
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
                            .background(dotColor)
                    )
                    Text(
                        text = label,
                        color = if (active || lit) DockDarkColors.InkStrong else DockDarkColors.InkPrimary,
                        fontFamily = FontFamily.Monospace,
                        fontWeight = FontWeight.Bold,
                        fontSize = 10.5.sp,
                        letterSpacing = 0.8.sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
                Text(
                    text = sublabel,
                    color = if (active) dotColor else DockDarkColors.InkMuted,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.Bold,
                    fontSize = 8.5.sp,
                    letterSpacing = 0.6.sp,
                    maxLines = 1
                )
            }
        } else {
            Column(
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(2.dp)
            ) {
                Row(
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Box(
                        modifier = Modifier
                            .size(5.dp)
                            .background(dotColor)
                    )
                    Text(
                        text = label,
                        color = if (active || lit) DockDarkColors.InkStrong else DockDarkColors.InkPrimary,
                        fontFamily = FontFamily.Monospace,
                        fontWeight = FontWeight.Bold,
                        fontSize = 9.5.sp,
                        letterSpacing = 0.6.sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
                Text(
                    text = sublabel,
                    color = if (active) dotColor else DockDarkColors.InkMuted,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.Bold,
                    fontSize = 8.sp,
                    letterSpacing = 0.5.sp,
                    maxLines = 1
                )
            }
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
        lit && !enabled -> DockDarkColors.Yellow
        lit && effectiveAccent == DockMacroAccent.LIVE -> DockDarkColors.LiveGreen
        lit && effectiveAccent == DockMacroAccent.AMBER -> DockDarkColors.Yellow
        lit && effectiveAccent == DockMacroAccent.GOLD -> DockDarkColors.Gold
        lit -> DockDarkColors.InkStrong
        effectiveAccent == DockMacroAccent.LIVE -> DockDarkColors.LiveBorder
        effectiveAccent == DockMacroAccent.AMBER -> DockDarkColors.YellowBorder
        effectiveAccent == DockMacroAccent.GOLD -> DockDarkColors.GoldBorder
        else -> DockDarkColors.Border
    }
    val bgColor = when {
        lit && !enabled -> PressedYellowSurface
        lit && effectiveAccent == DockMacroAccent.LIVE -> PressedGreenSurface
        lit && effectiveAccent == DockMacroAccent.AMBER -> PressedYellowSurface
        lit && effectiveAccent == DockMacroAccent.GOLD -> PressedGoldSurface
        lit -> DockDarkColors.SurfacePressed
        effectiveAccent == DockMacroAccent.LIVE -> DockDarkColors.LiveSurface
        effectiveAccent == DockMacroAccent.AMBER -> DockDarkColors.YellowSurface
        effectiveAccent == DockMacroAccent.GOLD -> DockDarkColors.GoldSurface
        else -> DockDarkColors.Canvas
    }
    val labelColor = when {
        !enabled && !lit -> DockDarkColors.InkMuted
        effectiveAccent == DockMacroAccent.GOLD -> DockDarkColors.Gold
        effectiveAccent == DockMacroAccent.LIVE -> DockDarkColors.LiveGreen
        else -> DockDarkColors.InkStrong
    }
    val hintColor = when {
        !enabled && !lit -> DockDarkColors.InkMuted
        effectiveAccent == DockMacroAccent.LIVE -> DockDarkColors.LiveGreen
        effectiveAccent == DockMacroAccent.AMBER -> DockDarkColors.Yellow
        effectiveAccent == DockMacroAccent.GOLD -> DockDarkColors.Gold
        else -> DockDarkColors.InkMuted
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
        DockTab.DECK -> DockDarkColors.InkStrong
        DockTab.HD2 -> DockDarkColors.Gold
        DockTab.INPUT -> DockDarkColors.Cyan
        DockTab.DISPLAY -> DockDarkColors.LiveGreen
    }
    val activeBorder = when (activeTab) {
        DockTab.DECK -> DockDarkColors.OverflowLine
        DockTab.HD2 -> DockDarkColors.GoldBorder
        DockTab.INPUT -> DockDarkColors.CyanBorder
        DockTab.DISPLAY -> DockDarkColors.LiveBorder
    }
    val activeSurface = when (activeTab) {
        DockTab.DECK -> DockDarkColors.CardHeader
        DockTab.HD2 -> DockDarkColors.GoldSurface
        DockTab.INPUT -> DockDarkColors.CyanSurface
        DockTab.DISPLAY -> DockDarkColors.LiveSurface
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
            containerColor = DockDarkColors.CardSurface,
            modifier = Modifier
                .border(1.dp, DockDarkColors.OverflowLine)
                .background(DockDarkColors.CardSurface)
        ) {
            DockTab.entries.forEach { tab ->
                val isSelected = tab == activeTab
                val tabAccent = when (tab) {
                    DockTab.DECK -> DockDarkColors.InkStrong
                    DockTab.HD2 -> DockDarkColors.Gold
                    DockTab.INPUT -> DockDarkColors.Cyan
                    DockTab.DISPLAY -> DockDarkColors.LiveGreen
                }
                val tabSurface = when (tab) {
                    DockTab.DECK -> DockDarkColors.CardHeader
                    DockTab.HD2 -> DockDarkColors.GoldSurface
                    DockTab.INPUT -> DockDarkColors.CyanSurface
                    DockTab.DISPLAY -> DockDarkColors.LiveSurface
                }

                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .background(if (isSelected) tabSurface else DockDarkColors.CardSurface)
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
                            .background(if (isSelected) tabAccent else DockDarkColors.OffDot)
                    )
                    Column(verticalArrangement = Arrangement.spacedBy(1.dp)) {
                        Text(
                            text = tab.label,
                            color = if (isSelected) tabAccent else DockDarkColors.InkStrong,
                            fontFamily = FontFamily.Monospace,
                            fontWeight = FontWeight.Bold,
                            fontSize = 10.sp,
                            letterSpacing = 0.9.sp
                        )
                        Text(
                            text = tab.subtitle,
                            color = DockDarkColors.InkMuted,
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
        lit && !enabled -> DockDarkColors.Yellow
        lit && accentGold -> DockDarkColors.Gold
        lit && selected -> DockDarkColors.LiveGreen
        lit -> DockDarkColors.InkStrong
        accentGold -> DockDarkColors.GoldBorder
        selected -> DockDarkColors.LiveBorder
        else -> DockDarkColors.Border
    }
    val bgColor = when {
        lit && !enabled -> PressedYellowSurface
        lit && accentGold -> PressedGoldSurface
        lit && selected -> PressedGreenSurface
        lit -> DockDarkColors.SurfacePressed
        accentGold -> DockDarkColors.GoldSurface
        selected -> DockDarkColors.LiveSurface
        else -> DockDarkColors.CardSurface
    }
    val inkColor = when {
        !enabled && !lit -> DockDarkColors.InkMuted
        accentGold -> DockDarkColors.Gold
        selected -> DockDarkColors.LiveGreen
        lit -> DockDarkColors.InkStrong
        else -> DockDarkColors.InkPrimary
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

private fun decodeBase64ImageBitmap(raw: String?): ImageBitmap? {
    if (raw.isNullOrBlank()) return null
    return runCatching {
        val payload = raw.substringAfter("base64,", raw).trim()
        if (payload.isEmpty()) return null
        val bytes = Base64.decode(payload, Base64.DEFAULT)
        if (bytes.isEmpty()) return null
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
    }.getOrNull()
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
