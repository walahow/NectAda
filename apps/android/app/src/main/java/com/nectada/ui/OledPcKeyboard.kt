package com.nectada.ui

import android.os.SystemClock
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

enum class ModifierKey(val label: String, val scan: Int, val extended: Boolean) {
    CTRL("CTRL", 0x1D, false),
    SHIFT("SHIFT", 0x2A, false),
    ALT("ALT", 0x38, false),
    WIN("WIN", 0x5B, true)
}

enum class ModifierLatchState {
    OFF,
    ONE_SHOT,
    LOCKED,
    HELD
}

data class PcKeyDef(
    val label: String,
    val shiftLabel: String? = null,
    val fnLabel: String? = null,
    val scan: Int,
    val extended: Boolean = false,
    val fnScan: Int? = null,
    val fnExtended: Boolean = false,
    val weight: Float = 1f,
    val repeatable: Boolean = false,
    val modifier: ModifierKey? = null,
    val isFnToggle: Boolean = false
)

private val OledKbCanvas = DockDarkColors.Canvas
private val OledKbKeySurface = DockDarkColors.CardSurface
private val OledKbModSurface = DockDarkColors.CardHeader
private val OledKbPressedFill = DockDarkColors.SurfacePressed
private val OledKbBorderRest = DockDarkColors.Border
private val OledKbBorderDisabled = DockDarkColors.BorderSubtle
private val OledKbInkPrimary = DockDarkColors.InkStrong
private val OledKbInkMuted = DockDarkColors.InkMuted
private val OledKbInkDisabled = DockDarkColors.InkDim
private val OledKbYellow = DockDarkColors.Yellow
private val OledKbYellowSurface = DockDarkColors.YellowSurface
private val OledKbLiveGreen = DockDarkColors.LiveGreen
private val OledKbLiveSurface = DockDarkColors.LiveSurface
private val OledKbCyan = DockDarkColors.Cyan
private val OledKbCyanSurface = DockDarkColors.CyanSurface

private const val MOD_TAP_MAX_MS = 260L
private const val MOD_DOUBLE_TAP_WINDOW_MS = 450L
private const val KEY_REPEAT_INITIAL_DELAY_MS = 380L
private const val KEY_REPEAT_INTERVAL_MS = 45L

private val PC_KEYBOARD_ROWS: List<List<PcKeyDef>> = listOf(
    // Row 1 (14 keys): ESC, 1..0/F1..F10, -/F11, =/F12, BKSP/DEL
    listOf(
        PcKeyDef(label = "ESC", scan = 0x01),
        PcKeyDef(label = "1", shiftLabel = "!", fnLabel = "F1", scan = 0x02, fnScan = 0x3B),
        PcKeyDef(label = "2", shiftLabel = "@", fnLabel = "F2", scan = 0x03, fnScan = 0x3C),
        PcKeyDef(label = "3", shiftLabel = "#", fnLabel = "F3", scan = 0x04, fnScan = 0x3D),
        PcKeyDef(label = "4", shiftLabel = "$", fnLabel = "F4", scan = 0x05, fnScan = 0x3E),
        PcKeyDef(label = "5", shiftLabel = "%", fnLabel = "F5", scan = 0x06, fnScan = 0x3F),
        PcKeyDef(label = "6", shiftLabel = "^", fnLabel = "F6", scan = 0x07, fnScan = 0x40),
        PcKeyDef(label = "7", shiftLabel = "&", fnLabel = "F7", scan = 0x08, fnScan = 0x41),
        PcKeyDef(label = "8", shiftLabel = "*", fnLabel = "F8", scan = 0x09, fnScan = 0x42),
        PcKeyDef(label = "9", shiftLabel = "(", fnLabel = "F9", scan = 0x0A, fnScan = 0x43),
        PcKeyDef(label = "0", shiftLabel = ")", fnLabel = "F10", scan = 0x0B, fnScan = 0x44),
        PcKeyDef(label = "-", shiftLabel = "_", fnLabel = "F11", scan = 0x0C, fnScan = 0x57),
        PcKeyDef(label = "=", shiftLabel = "+", fnLabel = "F12", scan = 0x0D, fnScan = 0x58),
        PcKeyDef(
            label = "BKSP",
            fnLabel = "DEL",
            scan = 0x0E,
            fnScan = 0x53,
            fnExtended = true,
            weight = 1.55f,
            repeatable = true
        )
    ),
    // Row 2 (14 keys): TAB, Q..P, [/INS, ]/HOME, \/PGUP
    listOf(
        PcKeyDef(label = "TAB", scan = 0x0F, weight = 1.35f),
        PcKeyDef(label = "Q", scan = 0x10),
        PcKeyDef(label = "W", scan = 0x11),
        PcKeyDef(label = "E", scan = 0x12),
        PcKeyDef(label = "R", scan = 0x13),
        PcKeyDef(label = "T", scan = 0x14),
        PcKeyDef(label = "Y", scan = 0x15),
        PcKeyDef(label = "U", scan = 0x16),
        PcKeyDef(label = "I", scan = 0x17),
        PcKeyDef(label = "O", scan = 0x18),
        PcKeyDef(label = "P", scan = 0x19),
        PcKeyDef(label = "[", shiftLabel = "{", fnLabel = "INS", scan = 0x1A, fnScan = 0x52, fnExtended = true),
        PcKeyDef(label = "]", shiftLabel = "}", fnLabel = "HOME", scan = 0x1B, fnScan = 0x47, fnExtended = true),
        PcKeyDef(
            label = "\\",
            shiftLabel = "|",
            fnLabel = "PGUP",
            scan = 0x2B,
            fnScan = 0x49,
            fnExtended = true,
            weight = 1.2f
        )
    ),
    // Row 3 (13 keys): CAPS, A..L, ;/END, '/PGDN, ENTER
    listOf(
        PcKeyDef(label = "CAPS", scan = 0x3A, weight = 1.55f),
        PcKeyDef(label = "A", scan = 0x1E),
        PcKeyDef(label = "S", scan = 0x1F),
        PcKeyDef(label = "D", scan = 0x20),
        PcKeyDef(label = "F", scan = 0x21),
        PcKeyDef(label = "G", scan = 0x22),
        PcKeyDef(label = "H", scan = 0x23),
        PcKeyDef(label = "J", scan = 0x24),
        PcKeyDef(label = "K", scan = 0x25),
        PcKeyDef(label = "L", scan = 0x26),
        PcKeyDef(label = ";", shiftLabel = ":", fnLabel = "END", scan = 0x27, fnScan = 0x4F, fnExtended = true),
        PcKeyDef(label = "'", shiftLabel = "\"", fnLabel = "PGDN", scan = 0x28, fnScan = 0x51, fnExtended = true),
        PcKeyDef(label = "ENTER", scan = 0x1C, weight = 1.85f)
    ),
    // Row 4 (13 keys): LSHIFT, Z..M, ,, ., //PRTSC, ↑, RSHIFT
    listOf(
        PcKeyDef(label = "SHIFT", scan = 0x2A, weight = 1.75f, modifier = ModifierKey.SHIFT),
        PcKeyDef(label = "Z", scan = 0x2C),
        PcKeyDef(label = "X", scan = 0x2D),
        PcKeyDef(label = "C", scan = 0x2E),
        PcKeyDef(label = "V", scan = 0x2F),
        PcKeyDef(label = "B", scan = 0x30),
        PcKeyDef(label = "N", scan = 0x31),
        PcKeyDef(label = "M", scan = 0x32),
        PcKeyDef(label = ",", shiftLabel = "<", scan = 0x33),
        PcKeyDef(label = ".", shiftLabel = ">", scan = 0x34),
        PcKeyDef(label = "/", shiftLabel = "?", fnLabel = "PRTSC", scan = 0x35, fnScan = 0x37, fnExtended = true),
        PcKeyDef(label = "↑", scan = 0x48, extended = true, repeatable = true),
        PcKeyDef(label = "SHIFT", scan = 0x36, weight = 1.35f, modifier = ModifierKey.SHIFT)
    ),
    // Row 5 (8 keys): CTRL, WIN, ALT, FN, SPACE, ←, ↓, →
    listOf(
        PcKeyDef(label = "CTRL", scan = 0x1D, weight = 1.3f, modifier = ModifierKey.CTRL),
        PcKeyDef(label = "WIN", scan = 0x5B, extended = true, weight = 1.15f, modifier = ModifierKey.WIN),
        PcKeyDef(label = "ALT", scan = 0x38, weight = 1.15f, modifier = ModifierKey.ALT),
        PcKeyDef(label = "FN", scan = 0x00, weight = 1.1f, isFnToggle = true),
        PcKeyDef(label = "SPACE", scan = 0x39, weight = 4.6f, repeatable = true),
        PcKeyDef(label = "←", scan = 0x4B, extended = true, repeatable = true),
        PcKeyDef(label = "↓", scan = 0x50, extended = true, repeatable = true),
        PcKeyDef(label = "→", scan = 0x4D, extended = true, repeatable = true)
    )
)

private class ModifierInteractionTracker {
    val lastTapUpMs = mutableMapOf<ModifierKey, Long>()
    val heldModifiers = mutableSetOf<ModifierKey>()
    val chordUsed = mutableSetOf<ModifierKey>()
}

@Composable
internal fun OledPcKeyboard(
    enabled: Boolean,
    modifierHoldOnly: Boolean = true,
    modifierStates: Map<ModifierKey, ModifierLatchState>,
    onModifierStateChange: (ModifierKey, ModifierLatchState) -> Unit,
    onKeyEvent: (scan: Int, extended: Boolean, pressed: Boolean) -> Unit,
    onActivity: () -> Unit,
    modifier: Modifier = Modifier
) {
    var fnActive by remember { mutableStateOf(false) }
    val tracker = remember { ModifierInteractionTracker() }

    LaunchedEffect(modifierHoldOnly) {
        fnActive = false
        tracker.lastTapUpMs.clear()
        tracker.heldModifiers.clear()
        tracker.chordUsed.clear()
    }

    val shiftState = modifierStates[ModifierKey.SHIFT] ?: ModifierLatchState.OFF
    val shiftEngaged = shiftState != ModifierLatchState.OFF

    BoxWithConstraints(
        modifier = modifier
            .background(OledKbCanvas)
    ) {
        val isUltraCompactWidth = maxWidth < 260.dp
        val isCompactWidth = maxWidth < 360.dp
        val isCompactHeight = maxHeight < 185.dp

        val keyGap: Dp = when {
            isUltraCompactWidth -> 1.5.dp
            isCompactWidth -> 2.dp
            else -> 4.dp
        }
        val rowGap: Dp = when {
            isCompactHeight -> 2.dp
            isCompactWidth -> 3.dp
            else -> 4.dp
        }
        val primaryFontSp = when {
            isUltraCompactWidth -> 7.5f
            isCompactWidth -> 8.5f
            maxWidth < 480.dp -> 9.5f
            else -> 11f
        }
        val secondaryFontSp = if (isCompactWidth) 6.5f else 7.5f
        val showSecondaryLegends = maxWidth >= 320.dp && maxHeight >= 170.dp

        Column(
            modifier = Modifier.fillMaxSize(),
            verticalArrangement = Arrangement.spacedBy(rowGap)
        ) {
            for (row in PC_KEYBOARD_ROWS) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f),
                    horizontalArrangement = Arrangement.spacedBy(keyGap)
                ) {
                    for (keyDef in row) {
                        OledPcKeyCap(
                            keyDef = keyDef,
                            enabled = enabled,
                            modifierHoldOnly = modifierHoldOnly,
                            fnActive = fnActive,
                            shiftEngaged = shiftEngaged,
                            modifierStates = modifierStates,
                            tracker = tracker,
                            primaryFontSp = primaryFontSp,
                            secondaryFontSp = secondaryFontSp,
                            showSecondaryLegends = showSecondaryLegends,
                            onSetFnActive = { fnActive = it },
                            onModifierStateChange = onModifierStateChange,
                            onKeyEvent = onKeyEvent,
                            onActivity = onActivity,
                            modifier = Modifier
                                .weight(keyDef.weight)
                                .fillMaxHeight()
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun OledPcKeyCap(
    keyDef: PcKeyDef,
    enabled: Boolean,
    modifierHoldOnly: Boolean,
    fnActive: Boolean,
    shiftEngaged: Boolean,
    modifierStates: Map<ModifierKey, ModifierLatchState>,
    tracker: ModifierInteractionTracker,
    primaryFontSp: Float,
    secondaryFontSp: Float,
    showSecondaryLegends: Boolean,
    onSetFnActive: (Boolean) -> Unit,
    onModifierStateChange: (ModifierKey, ModifierLatchState) -> Unit,
    onKeyEvent: (scan: Int, extended: Boolean, pressed: Boolean) -> Unit,
    onActivity: () -> Unit,
    modifier: Modifier = Modifier
) {
    val view = LocalView.current
    val scope = rememberCoroutineScope()
    var pressed by remember { mutableStateOf(false) }

    val currentEnabled by rememberUpdatedState(enabled)
    val currentModifierHoldOnly by rememberUpdatedState(modifierHoldOnly)
    val currentFnActive by rememberUpdatedState(fnActive)
    val currentModifierStates by rememberUpdatedState(modifierStates)
    val currentOnSetFnActive by rememberUpdatedState(onSetFnActive)
    val currentOnModifierStateChange by rememberUpdatedState(onModifierStateChange)
    val currentOnKeyEvent by rememberUpdatedState(onKeyEvent)
    val currentOnActivity by rememberUpdatedState(onActivity)

    val modKey = keyDef.modifier
    val modState = if (modKey != null) {
        modifierStates[modKey] ?: ModifierLatchState.OFF
    } else {
        ModifierLatchState.OFF
    }
    val hasFnMapping = keyDef.fnLabel != null && keyDef.fnScan != null
    val fnHighlighted = fnActive && (keyDef.isFnToggle || hasFnMapping)
    val isUtilityKey = keyDef.modifier != null ||
        keyDef.isFnToggle ||
        keyDef.weight > 1.15f ||
        keyDef.label == "ESC"

    val borderColor = when {
        !enabled -> OledKbBorderDisabled
        modKey != null && (modState == ModifierLatchState.HELD || modState == ModifierLatchState.LOCKED) -> OledKbLiveGreen
        modKey != null && modState == ModifierLatchState.ONE_SHOT -> OledKbYellow
        fnHighlighted -> OledKbCyan
        pressed -> OledKbInkPrimary
        else -> OledKbBorderRest
    }

    val fillColor = when {
        !enabled -> OledKbCanvas
        modKey != null && (modState == ModifierLatchState.HELD || modState == ModifierLatchState.LOCKED) -> OledKbLiveSurface
        modKey != null && modState == ModifierLatchState.ONE_SHOT -> OledKbYellowSurface
        keyDef.isFnToggle && fnActive -> OledKbCyanSurface
        pressed -> OledKbPressedFill
        isUtilityKey -> OledKbModSurface
        else -> OledKbKeySurface
    }

    val primaryTextColor = when {
        !enabled -> OledKbInkDisabled
        modKey != null && (modState == ModifierLatchState.HELD || modState == ModifierLatchState.LOCKED) -> OledKbLiveGreen
        modKey != null && modState == ModifierLatchState.ONE_SHOT -> OledKbYellow
        fnHighlighted -> OledKbCyan
        else -> OledKbInkPrimary
    }

    val primaryLabel = when {
        fnActive && keyDef.fnLabel != null -> keyDef.fnLabel
        shiftEngaged && keyDef.shiftLabel != null -> keyDef.shiftLabel
        else -> keyDef.label
    }

    val secondaryLabel = when {
        !showSecondaryLegends -> null
        fnActive && keyDef.fnLabel != null -> keyDef.label
        keyDef.fnLabel != null -> keyDef.fnLabel
        shiftEngaged && keyDef.shiftLabel != null -> keyDef.label
        keyDef.shiftLabel != null -> keyDef.shiftLabel
        else -> null
    }

    val accentTopBarColor: Color? = when {
        !enabled -> null
        modKey != null && (modState == ModifierLatchState.HELD || modState == ModifierLatchState.LOCKED) -> OledKbLiveGreen
        modKey != null && modState == ModifierLatchState.ONE_SHOT -> OledKbYellow
        keyDef.isFnToggle && fnActive -> OledKbCyan
        else -> null
    }

    Box(
        modifier = modifier
            .background(fillColor)
            .border(width = 1.dp, color = borderColor)
            .pointerInput(keyDef, enabled) {
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    down.consume()

                    if (!currentEnabled) {
                        view.performNectAdaRejectHaptic()
                        waitForUpOrCancellation()
                        return@awaitEachGesture
                    }

                    currentOnActivity()
                    view.performNectAdaTapHaptic()
                    pressed = true

                    when {
                        keyDef.isFnToggle -> {
                            val holdMode = currentModifierHoldOnly
                            if (holdMode) {
                                currentOnSetFnActive(true)
                            } else {
                                currentOnSetFnActive(!currentFnActive)
                            }
                            try {
                                waitForUpOrCancellation()
                            } finally {
                                pressed = false
                                if (holdMode) {
                                    currentOnSetFnActive(false)
                                }
                            }
                        }

                        modKey != null -> {
                            val holdMode = currentModifierHoldOnly
                            val prevState = currentModifierStates[modKey] ?: ModifierLatchState.OFF
                            val downMs = SystemClock.uptimeMillis()
                            tracker.heldModifiers.add(modKey)
                            tracker.chordUsed.remove(modKey)

                            if (prevState == ModifierLatchState.OFF) {
                                currentOnKeyEvent(modKey.scan, modKey.extended, true)
                                currentOnModifierStateChange(modKey, ModifierLatchState.HELD)
                            }

                            try {
                                waitForUpOrCancellation()
                            } finally {
                                pressed = false
                                tracker.heldModifiers.remove(modKey)
                                val nowMs = SystemClock.uptimeMillis()
                                val holdMs = nowMs - downMs
                                val usedInChord = tracker.chordUsed.remove(modKey)

                                if (holdMode) {
                                    // Non-toggle HOLD mode: behaves like a physical PC modifier key.
                                    currentOnKeyEvent(modKey.scan, modKey.extended, false)
                                    currentOnModifierStateChange(modKey, ModifierLatchState.OFF)
                                    tracker.lastTapUpMs.remove(modKey)
                                } else if (usedInChord) {
                                    currentOnKeyEvent(modKey.scan, modKey.extended, false)
                                    currentOnModifierStateChange(modKey, ModifierLatchState.OFF)
                                    tracker.lastTapUpMs.remove(modKey)
                                } else if (holdMs < MOD_TAP_MAX_MS) {
                                    when (prevState) {
                                        ModifierLatchState.OFF,
                                        ModifierLatchState.HELD -> {
                                            currentOnModifierStateChange(modKey, ModifierLatchState.ONE_SHOT)
                                            tracker.lastTapUpMs[modKey] = nowMs
                                        }
                                        ModifierLatchState.ONE_SHOT -> {
                                            val lastUp = tracker.lastTapUpMs[modKey] ?: 0L
                                            if (nowMs - lastUp <= MOD_DOUBLE_TAP_WINDOW_MS) {
                                                currentOnModifierStateChange(modKey, ModifierLatchState.LOCKED)
                                                view.performNectAdaConfirmHaptic()
                                                tracker.lastTapUpMs.remove(modKey)
                                            } else {
                                                currentOnKeyEvent(modKey.scan, modKey.extended, false)
                                                currentOnModifierStateChange(modKey, ModifierLatchState.OFF)
                                                tracker.lastTapUpMs.remove(modKey)
                                            }
                                        }
                                        ModifierLatchState.LOCKED -> {
                                            currentOnKeyEvent(modKey.scan, modKey.extended, false)
                                            currentOnModifierStateChange(modKey, ModifierLatchState.OFF)
                                            tracker.lastTapUpMs.remove(modKey)
                                        }
                                    }
                                } else {
                                    currentOnKeyEvent(modKey.scan, modKey.extended, false)
                                    currentOnModifierStateChange(modKey, ModifierLatchState.OFF)
                                    tracker.lastTapUpMs.remove(modKey)
                                }
                            }
                        }

                        else -> {
                            tracker.chordUsed.addAll(tracker.heldModifiers)
                            val fnScan = keyDef.fnScan
                            val useFn = currentFnActive && fnScan != null
                            val activeScan = if (useFn) fnScan else keyDef.scan
                            val activeExtended = if (useFn) keyDef.fnExtended else keyDef.extended

                            currentOnKeyEvent(activeScan, activeExtended, true)

                            var repeatJob: Job? = null
                            if (keyDef.repeatable) {
                                repeatJob = scope.launch {
                                    delay(KEY_REPEAT_INITIAL_DELAY_MS)
                                    while (true) {
                                        currentOnKeyEvent(activeScan, activeExtended, false)
                                        currentOnKeyEvent(activeScan, activeExtended, true)
                                        currentOnActivity()
                                        delay(KEY_REPEAT_INTERVAL_MS)
                                    }
                                }
                            }

                            try {
                                waitForUpOrCancellation()
                            } finally {
                                repeatJob?.cancel()
                                pressed = false
                                currentOnKeyEvent(activeScan, activeExtended, false)

                                currentModifierStates.forEach { (mod, state) ->
                                    if (state == ModifierLatchState.ONE_SHOT) {
                                        currentOnKeyEvent(mod.scan, mod.extended, false)
                                        currentOnModifierStateChange(mod, ModifierLatchState.OFF)
                                        tracker.lastTapUpMs.remove(mod)
                                    }
                                }
                            }
                        }
                    }
                }
            }
    ) {
        if (accentTopBarColor != null) {
            Box(
                modifier = Modifier
                    .align(Alignment.TopCenter)
                    .fillMaxWidth()
                    .height(2.dp)
                    .background(accentTopBarColor)
            )
        }

        if (secondaryLabel != null) {
            Text(
                text = secondaryLabel,
                color = if (enabled) OledKbInkMuted else OledKbInkDisabled,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.Normal,
                fontSize = secondaryFontSp.sp,
                maxLines = 1,
                softWrap = false,
                overflow = TextOverflow.Clip,
                modifier = Modifier
                    .align(Alignment.TopEnd)
                    .padding(top = 2.dp, end = 3.dp)
            )
        }

        val labelSizeSp = if (primaryLabel.length >= 4) {
            (primaryFontSp - 1.2f).coerceAtLeast(6.5f)
        } else {
            primaryFontSp
        }

        Text(
            text = primaryLabel,
            color = primaryTextColor,
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.Medium,
            fontSize = labelSizeSp.sp,
            maxLines = 1,
            softWrap = false,
            overflow = TextOverflow.Clip,
            modifier = Modifier
                .align(Alignment.Center)
                .padding(horizontal = 1.dp)
        )
    }
}
