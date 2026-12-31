package com.nectada.ui

import com.nectada.net.HidButton
import com.nectada.net.TouchPhase
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DisplayTouchMapperTest {

    @Test
    fun computeVideoViewportLetterboxesFitAndCropsFillAccurately() {
        // 20:9 phone screen (2400x1080) showing 16:9 video (1920x1080)
        val fit = computeVideoViewport(2400f, 1080f, 1920, 1080, DisplayScaleMode.FIT)
        assertEquals(240f, fit.left, 0.01f)
        assertEquals(0f, fit.top, 0.01f)
        assertEquals(1920f, fit.width, 0.01f)
        assertEquals(1080f, fit.height, 0.01f)

        val fill = computeVideoViewport(2400f, 1080f, 1920, 1080, DisplayScaleMode.FILL)
        assertEquals(0f, fill.left, 0.01f)
        assertEquals(-135f, fill.top, 0.01f)
        assertEquals(2400f, fill.width, 0.01f)
        assertEquals(1350f, fill.height, 0.01f)

        // Native 20:9 (2400x1080) on 20:9 phone (2720x1224): FIT fills 100% edge-to-edge with zero crop/bars
        val nativeFit = computeVideoViewport(2720f, 1224f, 2400, 1080, DisplayScaleMode.FIT)
        assertEquals(0f, nativeFit.left, 0.01f)
        assertEquals(0f, nativeFit.top, 0.01f)
        assertEquals(2720f, nativeFit.width, 0.01f)
        assertEquals(1224f, nativeFit.height, 0.01f)
    }

    @Test
    fun mapTouchToNormalizedRejectsLetterboxBarsUnlessClamped() {
        val vp = computeVideoViewport(2400f, 1080f, 1920, 1080, DisplayScaleMode.FIT)

        // Left pillarbox bar (x = 100 < left = 240)
        assertNull(mapTouchToNormalized(100f, 540f, vp, clampOutside = false))
        assertEquals(0 to 32768, mapTouchToNormalized(100f, 540f, vp, clampOutside = true))

        // Exact top-left, center, and bottom-right of video viewport
        assertEquals(0 to 0, mapTouchToNormalized(240f, 0f, vp, clampOutside = false))
        assertEquals(32768 to 32768, mapTouchToNormalized(1200f, 540f, vp, clampOutside = false))
        assertEquals(65535 to 65535, mapTouchToNormalized(2160f, 1080f, vp, clampOutside = false))
    }

    @Test
    fun directTouchEngineHandlesTapDragLongPressAndTwoFingerScroll() {
        val events = mutableListOf<String>()
        val engine = DisplayDirectTouchEngine(
            object : DirectTouchCallbacks {
                override fun onMouseMoveAbs(xNorm: Int, yNorm: Int) {
                    events += "ABS($xNorm,$yNorm)"
                }

                override fun onMouseButton(button: HidButton, pressed: Boolean) {
                    events += "BTN($button,$pressed)"
                }

                override fun onMouseWheel(deltaX: Int, deltaY: Int) {
                    events += "WHEEL($deltaX,$deltaY)"
                }

                override fun onHapticTap() {
                    events += "TAP_HAPTIC"
                }

                override fun onHapticConfirm() {
                    events += "CONFIRM_HAPTIC"
                }
            }
        )

        val vp = VideoViewport(0f, 0f, 1000f, 500f)

        // 1. Quick 1-finger tap at center -> ABS + LEFT down/up
        engine.onFrame(listOf(TouchSample(1L, 500f, 250f)), 100L, 1f, vp)
        engine.onFrame(emptyList(), 160L, 1f, vp)
        assertEquals(
            listOf("ABS(32768,32768)", "BTN(LEFT,true)", "BTN(LEFT,false)", "TAP_HAPTIC"),
            events
        )

        // 2. 1-finger drag (> 10 dp) -> LEFT down, continuous ABS, LEFT up
        events.clear()
        engine.onFrame(listOf(TouchSample(2L, 100f, 100f)), 300L, 1f, vp)
        engine.onFrame(listOf(TouchSample(2L, 150f, 100f)), 320L, 1f, vp)
        engine.onFrame(listOf(TouchSample(2L, 250f, 250f)), 340L, 1f, vp)
        engine.onFrame(emptyList(), 360L, 1f, vp)
        assertTrue(events.contains("BTN(LEFT,true)"))
        assertEquals("BTN(LEFT,false)", events.last())

        // 3. Long press (>= 450 ms stationary) -> Right click
        events.clear()
        engine.onFrame(listOf(TouchSample(3L, 500f, 250f)), 1000L, 1f, vp)
        engine.onFrame(listOf(TouchSample(3L, 502f, 250f)), 1500L, 1f, vp)
        engine.onFrame(emptyList(), 1550L, 1f, vp)
        assertTrue(events.contains("BTN(RIGHT,true)"))
        assertTrue(events.contains("BTN(RIGHT,false)"))
        assertTrue(events.contains("CONFIRM_HAPTIC"))

        // 4. 2-finger vertical drag -> wheel scroll
        events.clear()
        engine.onFrame(listOf(TouchSample(4L, 400f, 200f), TouchSample(5L, 450f, 200f)), 2000L, 1f, vp)
        engine.onFrame(listOf(TouchSample(4L, 400f, 230f), TouchSample(5L, 450f, 230f)), 2020L, 1f, vp)
        engine.onFrame(emptyList(), 2050L, 1f, vp)
        assertNotNull(events.firstOrNull { it.startsWith("WHEEL(") })
    }

    @Test
    fun nativeTouchEngineMapsMultiTouchSlotsRejectsLetterboxAndCancelsOnReset() {
        val events = mutableListOf<String>()
        val engine = DisplayNativeTouchEngine(
            object : NativeTouchCallbacks {
                override fun onTouchContact(
                    contactId: Int,
                    phase: TouchPhase,
                    xNorm: Int,
                    yNorm: Int
                ) {
                    events += "T($contactId,$phase,$xNorm,$yNorm)"
                }

                override fun onHapticTap() {
                    events += "HAPTIC"
                }
            }
        )
        val vp = VideoViewport(left = 200f, top = 0f, width = 1000f, height = 500f)

        // Touch starting in left letterbox bar (x = 50 < 200) must be ignored
        engine.onFrame(listOf(TouchSample(10L, 50f, 250f)), vp)
        assertTrue(events.isEmpty())

        // Finger 10 down at center (x = 700 -> 0.5, y = 250 -> 0.5)
        engine.onFrame(listOf(TouchSample(10L, 700f, 250f)), vp)
        assertEquals(listOf("T(0,DOWN,32768,32768)", "HAPTIC"), events)

        // Same position emits no duplicate MOVE; adding Finger 42 gets slot 1 without haptic
        events.clear()
        engine.onFrame(listOf(TouchSample(10L, 700f, 250f), TouchSample(42L, 1200f, 500f)), vp)
        assertEquals(listOf("T(1,DOWN,65535,65535)"), events)

        // Moving finger 10 into letterbox clamps to xNorm=0 while keeping finger 42 alive
        events.clear()
        engine.onFrame(listOf(TouchSample(10L, 50f, 250f), TouchSample(42L, 1200f, 500f)), vp)
        assertEquals(listOf("T(0,MOVE,0,32768)"), events)

        // Lifting finger 10 emits UP for slot 0; reset() cancels slot 1
        events.clear()
        engine.onFrame(listOf(TouchSample(42L, 1200f, 500f)), vp)
        assertEquals(listOf("T(0,UP,0,32768)"), events)

        events.clear()
        engine.reset()
        assertEquals(listOf("T(1,CANCEL,65535,65535)"), events)
    }
}
