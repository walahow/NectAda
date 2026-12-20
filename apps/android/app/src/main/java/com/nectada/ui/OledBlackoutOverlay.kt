package com.nectada.ui

import android.app.Activity
import android.os.Build
import android.view.WindowManager
import androidx.activity.compose.BackHandler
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat

/**
 * Pure #000000 OLED Blackout overlay that hides both navigation and status bars (immersive),
 * extends across display cutouts, and dims window brightness while keeping audio & camera alive.
 * Double-tap anywhere (or press Back) to wake immediately.
 */
@Composable
fun OledBlackoutOverlay(
    isLinked: Boolean,
    onWake: () -> Unit
) {
    val activity = LocalContext.current as? Activity
    val view = LocalView.current

    DisposableEffect(activity, view) {
        val window = activity?.window
        val prevBrightness =
            window?.attributes?.screenBrightness ?: WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE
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
                detectTapGestures(onDoubleTap = { onWake() })
            },
        contentAlignment = Alignment.Center
    ) {
        Column(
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
