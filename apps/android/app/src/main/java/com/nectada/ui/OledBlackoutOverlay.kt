package com.nectada.ui

import android.app.Activity
import android.os.Build
import android.view.Display
import android.view.WindowManager
import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import kotlinx.coroutines.delay

/**
 * Pure #000000 OLED Blackout overlay that hides both navigation and status bars (immersive),
 * drops display refresh rate to its lowest supported mode, extends across display cutouts,
 * and auto-fades the wake hint to true 0-pixel #000000 after 4 seconds (single tap to peek,
 * double-tap anywhere or press Back to wake immediately).
 */
@Composable
fun OledBlackoutOverlay(
    isLinked: Boolean,
    onWake: () -> Unit
) {
    val activity = LocalContext.current as? Activity
    val view = LocalView.current

    var hintTrigger by remember { mutableIntStateOf(0) }
    var hintVisible by remember { mutableStateOf(true) }

    LaunchedEffect(hintTrigger) {
        hintVisible = true
        delay(4_000L)
        hintVisible = false
    }

    val hintAlphaState = animateFloatAsState(
        targetValue = if (hintVisible) 1f else 0f,
        animationSpec = tween(durationMillis = 450),
        label = "oledHintAlpha"
    )

    DisposableEffect(activity, view) {
        val window = activity?.window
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
                screenBrightness = 0.01f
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

    BackHandler(onBack = onWake)

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(NectAdaColors.OledBlack)
            .pointerInput(Unit) {
                detectTapGestures(
                    onTap = { hintTrigger++ },
                    onDoubleTap = { onWake() }
                )
            },
        contentAlignment = Alignment.Center
    ) {
        Column(
            modifier = Modifier.graphicsLayer { alpha = hintAlphaState.value },
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            if (isLinked) {
                Canvas(modifier = Modifier.size(6.dp)) {
                    val side = size.minDimension * 0.72f
                    val topLeft = Offset((size.width - side) / 2f, (size.height - side) / 2f)
                    rotate(45f) {
                        drawRect(
                            color = Color(0xFF103818),
                            topLeft = topLeft,
                            size = Size(side, side)
                        )
                    }
                }
            }
            Text(
                text = "DOUBLE TAP TO WAKE",
                color = Color(0xFF1E1E1E),
                fontFamily = FontFamily.Monospace,
                fontSize = 10.sp,
                letterSpacing = 1.8.sp
            )
        }
    }
}
