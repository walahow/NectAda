package com.nectada.ui

import android.os.Build
import android.view.HapticFeedbackConstants
import android.view.View
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import kotlinx.coroutines.delay

/**
 * Crisp mechanical-style haptic tick for normal button presses (stronger and more responsive
 * than CLOCK_TICK on linear/ERM Android vibration motors without playing any audio click).
 */
internal fun View.performNectAdaTapHaptic() {
    performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
}

/**
 * Distinct confirmation haptic for state commits (swap completed, PIN rotated, layout reset).
 */
internal fun View.performNectAdaConfirmHaptic() {
    val code = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
        HapticFeedbackConstants.CONFIRM
    } else {
        HapticFeedbackConstants.VIRTUAL_KEY
    }
    performHapticFeedback(code)
}

/**
 * Distinct rejection haptic when a control requires an active PC link or hits a boundary.
 */
internal fun View.performNectAdaRejectHaptic() {
    val code = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
        HapticFeedbackConstants.REJECT
    } else {
        HapticFeedbackConstants.LONG_PRESS
    }
    performHapticFeedback(code)
}

/**
 * Brief visual afterglow pulse triggered on tap so even a quick 30ms touch visibly flashes
 * and confirms input on OLED surfaces.
 */
@Composable
internal fun rememberTapPulse(durationMs: Long = 190L): Pair<Boolean, () -> Unit> {
    var pulseTick by remember { mutableIntStateOf(0) }
    var pulsing by remember { mutableStateOf(false) }

    LaunchedEffect(pulseTick) {
        if (pulseTick == 0) return@LaunchedEffect
        pulsing = true
        delay(durationMs)
        pulsing = false
    }

    return pulsing to { pulseTick++ }
}
