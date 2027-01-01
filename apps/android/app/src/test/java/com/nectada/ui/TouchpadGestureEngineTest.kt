package com.nectada.ui

import com.nectada.net.HidButton
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class TouchpadGestureEngineTest {

    private sealed interface Event {
        data class Move(val dx: Int, val dy: Int) : Event
        data class Button(val button: HidButton, val pressed: Boolean) : Event
        data class Wheel(val dx: Int, val dy: Int) : Event
        data object Haptic : Event
    }

    private class RecordingCallbacks : TouchpadCallbacks {
        val events = mutableListOf<Event>()

        override fun onMouseMove(dx: Int, dy: Int) {
            events += Event.Move(dx, dy)
        }

        override fun onMouseButton(button: HidButton, pressed: Boolean) {
            events += Event.Button(button, pressed)
        }

        override fun onMouseWheel(deltaX: Int, deltaY: Int) {
            events += Event.Wheel(deltaX, deltaY)
        }

        override fun onHapticTap() {
            events += Event.Haptic
        }

        fun moves(): List<Event.Move> = events.filterIsInstance<Event.Move>()
        fun buttons(): List<Event.Button> = events.filterIsInstance<Event.Button>()
        fun wheels(): List<Event.Wheel> = events.filterIsInstance<Event.Wheel>()
        fun hapticCount(): Int = events.count { it is Event.Haptic }
    }

    // -------------------------------------------------------------------------
    // InputLayoutConfig & InputPadConfig tests
    // -------------------------------------------------------------------------

    @Test
    fun inputLayoutSanitizeSwapResizeOrientationAndVisibility() {
        val broken = InputLayoutConfig(
            order = listOf(InputSectionId.TOUCHPAD, InputSectionId.TOUCHPAD),
            splitFraction = Float.NaN,
            hiddenSections = InputSectionId.entries.toSet()
        ).sanitized()

        assertEquals(listOf(InputSectionId.TOUCHPAD, InputSectionId.KEYBOARD), broken.order)
        assertEquals(InputLayoutConfig.DEFAULT_SPLIT_FRACTION, broken.splitFraction, 1e-4f)
        assertEquals(listOf(InputSectionId.TOUCHPAD), broken.visibleSections())
        assertFalse(InputSectionId.TOUCHPAD in broken.hiddenSections)

        val swapped = InputLayoutConfig().swapSections()
        assertEquals(listOf(InputSectionId.TOUCHPAD, InputSectionId.KEYBOARD), swapped.order)

        val clampedHigh = InputLayoutConfig().resizeSplit(10.0f)
        assertEquals(InputLayoutConfig.MAX_SPLIT_FRACTION, clampedHigh.splitFraction, 1e-4f)

        val clampedLow = InputLayoutConfig().resizeSplit(-10.0f)
        assertEquals(InputLayoutConfig.MIN_SPLIT_FRACTION, clampedLow.splitFraction, 1e-4f)

        val nanResize = clampedHigh.resizeSplit(Float.NaN)
        assertEquals(clampedHigh.splitFraction, nanResize.splitFraction, 1e-4f)

        val stacked = InputLayoutConfig().toggleOrientation()
        assertEquals(InputSplitOrientation.STACKED, stacked.splitOrientation)
        assertEquals(InputSplitOrientation.SIDE_BY_SIDE, stacked.toggleOrientation().splitOrientation)

        // Hide keyboard -> only touchpad visible.
        val kbHidden = InputLayoutConfig().toggleVisibility(InputSectionId.KEYBOARD)
        assertEquals(listOf(InputSectionId.TOUCHPAD), kbHidden.visibleSections())

        // Attempting to hide the final visible section must be refused.
        val refusedBothHidden = kbHidden.toggleVisibility(InputSectionId.TOUCHPAD)
        assertEquals(listOf(InputSectionId.TOUCHPAD), refusedBothHidden.visibleSections())
        assertFalse(InputSectionId.TOUCHPAD in refusedBothHidden.hiddenSections)

        // Hide touchpad from default -> only keyboard visible.
        val padHidden = InputLayoutConfig().toggleVisibility(InputSectionId.TOUCHPAD)
        assertEquals(listOf(InputSectionId.KEYBOARD), padHidden.visibleSections())
        assertEquals(
            listOf(InputSectionId.KEYBOARD, InputSectionId.TOUCHPAD),
            padHidden.toggleVisibility(InputSectionId.TOUCHPAD).visibleSections()
        )
    }

    @Test
    fun inputPadPrefsStoreRoundtripsAndSanitizes() {
        val custom = InputPadConfig(
            layout = InputLayoutConfig()
                .swapSections()
                .toggleOrientation()
                .resizeSplit(-0.14f)
                .toggleVisibility(InputSectionId.KEYBOARD),
            touchpadMode = TouchpadMode.LMR_BUTTONS,
            pointerSpeed = 2.4f,
            scrollSpeed = 1.75f,
            naturalScroll = true,
            tapToClick = false,
            pointerAccel = false,
            imeLiveMode = false,
            touchpadHz = TouchpadHzMode.MAX,
            modifierHoldOnly = true
        )

        val encoded = InputPadPrefsStore.encode(custom)
        val decoded = InputPadPrefsStore.decode(encoded)

        assertEquals(custom.layout.order, decoded.layout.order)
        assertEquals(custom.layout.splitOrientation, decoded.layout.splitOrientation)
        assertEquals(custom.layout.splitFraction, decoded.layout.splitFraction, 1e-4f)
        assertEquals(custom.layout.hiddenSections, decoded.layout.hiddenSections)
        assertEquals(TouchpadMode.LMR_BUTTONS, decoded.touchpadMode)
        assertEquals(2.4f, decoded.pointerSpeed, 1e-4f)
        assertEquals(1.75f, decoded.scrollSpeed, 1e-4f)
        assertTrue(decoded.naturalScroll)
        assertFalse(decoded.tapToClick)
        assertFalse(decoded.pointerAccel)
        assertFalse(decoded.imeLiveMode)
        assertEquals(TouchpadHzMode.MAX, decoded.touchpadHz)
        assertTrue(decoded.modifierHoldOnly)

        // Default config enforces LMR_BUTTONS + hold-only modifiers.
        val defaults = InputPadConfig()
        assertEquals(TouchpadMode.LMR_BUTTONS, defaults.touchpadMode)
        assertTrue(defaults.modifierHoldOnly)

        // Fallback & clamping on malformed / out-of-range / legacy inputs.
        assertEquals(InputPadConfig(), InputPadPrefsStore.decode(null))
        assertEquals(InputPadConfig(), InputPadPrefsStore.decode("{broken json"))
        val legacyDecoded = InputPadPrefsStore.decode(
            """{"touchpadMode":"GESTURE","modifierHoldOnly":false,"pointerSpeed":1.5}"""
        )
        assertEquals(TouchpadMode.LMR_BUTTONS, legacyDecoded.touchpadMode)
        assertTrue(legacyDecoded.modifierHoldOnly)
        assertEquals(1.5f, legacyDecoded.pointerSpeed, 1e-4f)

        val clamped = InputPadConfig(
            touchpadMode = TouchpadMode.GESTURE,
            pointerSpeed = 99f,
            scrollSpeed = -4f,
            modifierHoldOnly = false
        ).sanitized()
        assertEquals(TouchpadMode.LMR_BUTTONS, clamped.touchpadMode)
        assertTrue(clamped.modifierHoldOnly)
        assertEquals(InputPadConfig.MAX_POINTER_SPEED, clamped.pointerSpeed, 1e-4f)
        assertEquals(InputPadConfig.MIN_SCROLL_SPEED, clamped.scrollSpeed, 1e-4f)
    }

    // -------------------------------------------------------------------------
    // TouchpadGestureEngine tests
    // -------------------------------------------------------------------------

    @Test
    fun oneFingerSubPixelRemainderAccumulatesWithoutTruncationLoss() {
        val cb = RecordingCallbacks()
        val engine = TouchpadGestureEngine(cb)
        val cfg = InputPadConfig(pointerSpeed = 1.0f, pointerAccel = false)
        // density = 2.0 -> 0.5 px = 0.25 dp -> 0.25 * 1.0 * 1.45 = 0.3625 per step.
        // Over 10 steps total = 3.625 -> should emit total dx == 3 (never 0!).
        engine.onFrame(listOf(TouchSample(1L, 100f, 100f)), 0L, 2.0f, cfg)
        for (i in 1..10) {
            engine.onFrame(listOf(TouchSample(1L, 100f + i * 0.5f, 100f)), i * 16L, 2.0f, cfg)
        }
        engine.onFrame(emptyList(), 300L, 2.0f, cfg)

        val totalDx = cb.moves().sumOf { it.dx }
        assertEquals(3, totalDx)
        assertTrue(cb.buttons().isEmpty())
    }

    @Test
    fun oneFingerPointerAccelOutpacesLinearOnFastSwipe() {
        val linearCb = RecordingCallbacks()
        val accelCb = RecordingCallbacks()
        val linearEngine = TouchpadGestureEngine(linearCb)
        val accelEngine = TouchpadGestureEngine(accelCb)

        val linearCfg = InputPadConfig(pointerSpeed = 1.0f, pointerAccel = false)
        val accelCfg = InputPadConfig(pointerSpeed = 1.0f, pointerAccel = true)

        // Fast swipe: 40 dp in 16 ms (~2500 dp/s).
        linearEngine.onFrame(listOf(TouchSample(1L, 0f, 0f)), 0L, 1.0f, linearCfg)
        linearEngine.onFrame(listOf(TouchSample(1L, 40f, 0f)), 16L, 1.0f, linearCfg)
        linearEngine.onFrame(emptyList(), 300L, 1.0f, linearCfg)

        accelEngine.onFrame(listOf(TouchSample(1L, 0f, 0f)), 0L, 1.0f, accelCfg)
        accelEngine.onFrame(listOf(TouchSample(1L, 40f, 0f)), 16L, 1.0f, accelCfg)
        accelEngine.onFrame(emptyList(), 300L, 1.0f, accelCfg)

        val linearDx = linearCb.moves().sumOf { it.dx }
        val accelDx = accelCb.moves().sumOf { it.dx }
        assertEquals(58, linearDx) // 40 * 1.45 = 58
        assertTrue("Expected accelDx ($accelDx) > linearDx ($linearDx)", accelDx > linearDx * 2)
    }

    @Test
    fun oneFingerTapEmitsLeftClickAndRespectsTapToClickToggle() {
        val cb = RecordingCallbacks()
        val engine = TouchpadGestureEngine(cb)
        val enabledCfg = InputPadConfig(tapToClick = true)

        engine.onFrame(listOf(TouchSample(1L, 200f, 200f)), 100L, 2.0f, enabledCfg)
        engine.onFrame(listOf(TouchSample(1L, 206f, 204f)), 150L, 2.0f, enabledCfg) // ~3.6 dp travel
        engine.onFrame(emptyList(), 220L, 2.0f, enabledCfg) // 120 ms <= 190 ms

        assertEquals(
            listOf(Event.Button(HidButton.LEFT, true), Event.Button(HidButton.LEFT, false)),
            cb.buttons()
        )
        assertEquals(1, cb.hapticCount())

        // Suppressed when tapToClick = false.
        val cbOff = RecordingCallbacks()
        val engineOff = TouchpadGestureEngine(cbOff)
        val disabledCfg = InputPadConfig(tapToClick = false)

        engineOff.onFrame(listOf(TouchSample(1L, 200f, 200f)), 100L, 2.0f, disabledCfg)
        engineOff.onFrame(emptyList(), 180L, 2.0f, disabledCfg)

        assertTrue(cbOff.buttons().isEmpty())
        assertEquals(0, cbOff.hapticCount())
    }

    @Test
    fun oneFingerTapAndDragHoldsLeftButtonDuringDragAndReleasesOnLift() {
        val cb = RecordingCallbacks()
        val engine = TouchpadGestureEngine(cb)
        val cfg = InputPadConfig(tapToClick = true, pointerAccel = false, pointerSpeed = 1.0f)

        // First tap -> single Left click.
        engine.onFrame(listOf(TouchSample(1L, 100f, 100f)), 100L, 1.0f, cfg)
        engine.onFrame(emptyList(), 160L, 1.0f, cfg)

        // Second touch within 230 ms and 28 dp, then drag > 4 dp.
        engine.onFrame(listOf(TouchSample(2L, 104f, 100f)), 260L, 1.0f, cfg)
        engine.onFrame(listOf(TouchSample(2L, 120f, 100f)), 290L, 1.0f, cfg)
        engine.onFrame(listOf(TouchSample(2L, 140f, 110f)), 320L, 1.0f, cfg)
        engine.onFrame(emptyList(), 420L, 1.0f, cfg)

        assertEquals(
            listOf(
                Event.Button(HidButton.LEFT, true),
                Event.Button(HidButton.LEFT, false),
                Event.Button(HidButton.LEFT, true),
                Event.Button(HidButton.LEFT, false)
            ),
            cb.buttons()
        )
        // Verify LEFT DOWN for drag was emitted strictly before the drag moves, and LEFT UP after.
        val dragDownIdx = cb.events.indexOfLast { it == Event.Button(HidButton.LEFT, true) }
        val dragUpIdx = cb.events.indexOfLast { it == Event.Button(HidButton.LEFT, false) }
        val firstMoveIdx = cb.events.indexOfFirst { it is Event.Move }
        val lastMoveIdx = cb.events.indexOfLast { it is Event.Move }
        assertTrue(firstMoveIdx > dragDownIdx)
        assertTrue(lastMoveIdx < dragUpIdx)
        assertTrue(cb.moves().sumOf { it.dx } > 0)
    }

    @Test
    fun oneFingerDoubleTapEmitsTwoLeftClicks() {
        val cb = RecordingCallbacks()
        val engine = TouchpadGestureEngine(cb)
        val cfg = InputPadConfig(tapToClick = true)

        // Tap 1
        engine.onFrame(listOf(TouchSample(1L, 100f, 100f)), 100L, 1.0f, cfg)
        engine.onFrame(emptyList(), 160L, 1.0f, cfg)

        // Tap 2 within 230 ms, lifted quickly without dragging
        engine.onFrame(listOf(TouchSample(2L, 102f, 101f)), 260L, 1.0f, cfg)
        engine.onFrame(emptyList(), 320L, 1.0f, cfg)

        assertEquals(
            listOf(
                Event.Button(HidButton.LEFT, true),
                Event.Button(HidButton.LEFT, false),
                Event.Button(HidButton.LEFT, true),
                Event.Button(HidButton.LEFT, false)
            ),
            cb.buttons()
        )
        assertEquals(2, cb.hapticCount())
    }

    @Test
    fun twoFingerTapEmitsRightClick() {
        val cb = RecordingCallbacks()
        val engine = TouchpadGestureEngine(cb)
        val cfg = InputPadConfig(tapToClick = true)

        engine.onFrame(listOf(TouchSample(1L, 100f, 100f)), 100L, 1.0f, cfg)
        engine.onFrame(
            listOf(TouchSample(1L, 100f, 100f), TouchSample(2L, 180f, 100f)),
            115L,
            1.0f,
            cfg
        )
        engine.onFrame(emptyList(), 200L, 1.0f, cfg)

        assertEquals(
            listOf(Event.Button(HidButton.RIGHT, true), Event.Button(HidButton.RIGHT, false)),
            cb.buttons()
        )
        assertEquals(1, cb.hapticCount())
        assertTrue(cb.moves().isEmpty())
    }

    @Test
    fun twoFingerScrollHandlesStandardAndNaturalVerticalAndHorizontalDirections() {
        val stdCb = RecordingCallbacks()
        val stdEngine = TouchpadGestureEngine(stdCb)
        val stdCfg = InputPadConfig(scrollSpeed = 1.0f, naturalScroll = false)

        // Standard vertical down drag (cdy = +20 dp, tiny jitter cdx = +2 dp locked out).
        stdEngine.onFrame(
            listOf(TouchSample(1L, 100f, 100f), TouchSample(2L, 180f, 100f)),
            0L,
            1.0f,
            stdCfg
        )
        stdEngine.onFrame(
            listOf(TouchSample(1L, 102f, 120f), TouchSample(2L, 182f, 120f)),
            16L,
            1.0f,
            stdCfg
        )
        // Standard horizontal right drag (cdx = +20 dp, tiny jitter cdy = +2 dp locked out).
        stdEngine.onFrame(
            listOf(TouchSample(1L, 122f, 122f), TouchSample(2L, 202f, 122f)),
            32L,
            1.0f,
            stdCfg
        )
        stdEngine.onFrame(emptyList(), 250L, 1.0f, stdCfg)

        assertEquals(2, stdCb.wheels().size)
        assertEquals(Event.Wheel(dx = 0, dy = -64), stdCb.wheels()[0]) // 20 * 3.2 = 64 -> -64
        assertEquals(Event.Wheel(dx = 64, dy = 0), stdCb.wheels()[1])

        // Natural scroll reverses both axes.
        val natCb = RecordingCallbacks()
        val natEngine = TouchpadGestureEngine(natCb)
        val natCfg = InputPadConfig(scrollSpeed = 1.0f, naturalScroll = true)

        natEngine.onFrame(
            listOf(TouchSample(1L, 100f, 100f), TouchSample(2L, 180f, 100f)),
            0L,
            1.0f,
            natCfg
        )
        natEngine.onFrame(
            listOf(TouchSample(1L, 100f, 120f), TouchSample(2L, 180f, 120f)),
            16L,
            1.0f,
            natCfg
        )
        natEngine.onFrame(
            listOf(TouchSample(1L, 120f, 120f), TouchSample(2L, 200f, 120f)),
            32L,
            1.0f,
            natCfg
        )
        natEngine.onFrame(emptyList(), 250L, 1.0f, natCfg)

        assertEquals(2, natCb.wheels().size)
        assertEquals(Event.Wheel(dx = 0, dy = 64), natCb.wheels()[0])
        assertEquals(Event.Wheel(dx = -64, dy = 0), natCb.wheels()[1])
    }

    @Test
    fun threeFingerTapEmitsMiddleClick() {
        val cb = RecordingCallbacks()
        val engine = TouchpadGestureEngine(cb)
        val cfg = InputPadConfig(tapToClick = true)

        engine.onFrame(
            listOf(
                TouchSample(1L, 100f, 100f),
                TouchSample(2L, 160f, 100f),
                TouchSample(3L, 220f, 100f)
            ),
            100L,
            1.0f,
            cfg
        )
        engine.onFrame(emptyList(), 210L, 1.0f, cfg)

        assertEquals(
            listOf(Event.Button(HidButton.MIDDLE, true), Event.Button(HidButton.MIDDLE, false)),
            cb.buttons()
        )
        assertEquals(1, cb.hapticCount())
    }

    @Test
    fun resetReleasesActiveTapDragHoldCleanly() {
        val cb = RecordingCallbacks()
        val engine = TouchpadGestureEngine(cb)
        val cfg = InputPadConfig(tapToClick = true)

        // Tap 1
        engine.onFrame(listOf(TouchSample(1L, 100f, 100f)), 100L, 1.0f, cfg)
        engine.onFrame(emptyList(), 150L, 1.0f, cfg)

        // Hold > 140 ms to latch tap-drag without moving
        engine.onFrame(listOf(TouchSample(2L, 100f, 100f)), 250L, 1.0f, cfg)
        engine.onFrame(listOf(TouchSample(2L, 100f, 100f)), 420L, 1.0f, cfg)

        assertEquals(Event.Button(HidButton.LEFT, true), cb.buttons().last())

        // Reset mid-drag must emit LEFT UP cleanly (and second reset is a no-op).
        engine.reset()
        engine.reset()

        assertEquals(
            listOf(
                Event.Button(HidButton.LEFT, true),
                Event.Button(HidButton.LEFT, false),
                Event.Button(HidButton.LEFT, true),
                Event.Button(HidButton.LEFT, false)
            ),
            cb.buttons()
        )
    }

    // -------------------------------------------------------------------------
    // computeImeTextDiff tests
    // -------------------------------------------------------------------------

    @Test
    fun computeImeTextDiffHandlesTypingSwipeAutocorrectBackspaceAndEmpty() {
        // Typing new characters
        assertEquals(
            ImeTextDiff(backspaces = 0, insertText = "a"),
            computeImeTextDiff(IME_SENTINEL, "${IME_SENTINEL}a")
        )
        assertEquals(
            ImeTextDiff(backspaces = 0, insertText = "b"),
            computeImeTextDiff("${IME_SENTINEL}a", "${IME_SENTINEL}ab")
        )

        // Swipe word insertion
        assertEquals(
            ImeTextDiff(backspaces = 0, insertText = "hello "),
            computeImeTextDiff(IME_SENTINEL, "${IME_SENTINEL}hello ")
        )

        // Autocorrect suffix replacement ("teh" -> "the")
        assertEquals(
            ImeTextDiff(backspaces = 2, insertText = "he"),
            computeImeTextDiff("${IME_SENTINEL}teh", "${IME_SENTINEL}the")
        )

        // Deleting sentinel on an empty field emits 1 backspace
        assertEquals(
            ImeTextDiff(backspaces = 1, insertText = ""),
            computeImeTextDiff(IME_SENTINEL, "")
        )

        // Normal single backspace with sentinel intact
        assertEquals(
            ImeTextDiff(backspaces = 1, insertText = ""),
            computeImeTextDiff("${IME_SENTINEL}hi", "${IME_SENTINEL}h")
        )

        // Empty-to-empty is a no-op
        assertEquals(
            ImeTextDiff(backspaces = 0, insertText = ""),
            computeImeTextDiff(IME_SENTINEL, IME_SENTINEL)
        )
        assertEquals(
            ImeTextDiff(backspaces = 0, insertText = ""),
            computeImeTextDiff("", "")
        )
    }

    @Test
    fun edgeMotionGlidesWhenDraggingFromInteriorToEdgeAndIgnoresEdgeStart() {
        val cb = RecordingCallbacks()
        val engine = TouchpadGestureEngine(cb)
        val cfg = InputPadConfig(pointerSpeed = 1.0f, pointerAccel = false, tapToClick = true)
        val w = 300f
        val h = 200f

        // 1. Touch starting directly on the right edge (not in interior) must NOT trigger edge glide.
        engine.onFrame(listOf(TouchSample(1L, 295f, 100f)), 0L, 1.0f, cfg, w, h)
        engine.onFrame(listOf(TouchSample(1L, 298f, 100f)), 16L, 1.0f, cfg, w, h)
        val beforeEdgeStartMoves = cb.moves().size
        val (sx, sy) = engine.onTick(48L, 1.0f, cfg, w, h)
        assertEquals(0f, sx, 1e-4f)
        assertEquals(0f, sy, 1e-4f)
        assertEquals(beforeEdgeStartMoves, cb.moves().size)
        engine.onFrame(emptyList(), 100L, 1.0f, cfg, w, h)

        // 2. Tap-and-drag from center to right edge (like selecting a paragraph):
        //    holding still at the edge must continue emitting +dx moves while LEFT remains held!
        engine.onFrame(listOf(TouchSample(2L, 150f, 100f)), 200L, 1.0f, cfg, w, h)
        engine.onFrame(emptyList(), 250L, 1.0f, cfg, w, h)

        // Second touch in center (interior tick emits 0) -> drag into Stage 1 inner edge band
        // (x = 287 -> 13 dp from right edge, inside 18..9 dp band).
        engine.onFrame(listOf(TouchSample(3L, 150f, 100f)), 320L, 1.0f, cfg, w, h)
        assertEquals(0f to 0f, engine.onTick(356L, 1.0f, cfg, w, h))
        engine.onFrame(listOf(TouchSample(3L, 287f, 100f)), 360L, 1.0f, cfg, w, h)
        assertEquals(Event.Button(HidButton.LEFT, true), cb.buttons().last())

        val beforeStage1 = cb.moves().sumOf { it.dx }
        var stage1EdgeX = 0f
        for (i in 1..4) {
            val t = 360L + i * 16L
            val (ex, ey) = engine.onTick(t, 1.0f, cfg, w, h)
            stage1EdgeX = ex
            assertEquals(0f, ey, 1e-4f)
        }
        val stage1Delta = cb.moves().sumOf { it.dx } - beforeStage1
        assertTrue("Expected Stage 1 edgeX in (0, 0.5], got $stage1EdgeX", stage1EdgeX in 0.01f..0.5f)
        assertTrue("Expected positive slow Stage 1 glide, got $stage1Delta", stage1Delta in 4..14)

        // Push all the way onto Stage 2 outer rim (x = 299) WITH micro-jitter onFrame() calls
        // to prove Stage 2 glides cleanly faster than Stage 1 and jitter never starves onTick()!
        engine.onFrame(listOf(TouchSample(3L, 299f, 100f)), 440L, 1.0f, cfg, w, h)
        val beforeStage2 = cb.moves().sumOf { it.dx }
        var stage2EdgeX = 0f
        for (i in 1..4) {
            val t = 440L + i * 16L
            engine.onFrame(listOf(TouchSample(3L, 299f + (i % 2) * 0.1f, 100f)), t - 2L, 1.0f, cfg, w, h)
            val (ex, ey) = engine.onTick(t, 1.0f, cfg, w, h)
            stage2EdgeX = ex
            assertEquals(0f, ey, 1e-4f)
        }
        val stage2Delta = cb.moves().sumOf { it.dx } - beforeStage2
        assertTrue("Expected Stage 2 edgeX > 0.5, got $stage2EdgeX", stage2EdgeX > 0.5f)
        assertTrue(
            "Expected Stage 2 ($stage2Delta) to be significantly faster than Stage 1 ($stage1Delta)",
            stage2Delta > stage1Delta * 3
        )

        // Finger 22 dp inside the right edge (outside 18 dp edge zone) must NOT trigger edge-motion.
        engine.onFrame(listOf(TouchSample(3L, 278f, 100f)), 520L, 1.0f, cfg, w, h)
        val movesAfterReturn = cb.moves().sumOf { it.dx }
        val (rx, ry) = engine.onTick(540L, 1.0f, cfg, w, h)
        assertEquals(0f, rx, 1e-4f)
        assertEquals(0f, ry, 1e-4f)
        assertEquals(movesAfterReturn, cb.moves().sumOf { it.dx })

        // Lifting finger releases LEFT button cleanly and stops edge-motion.
        engine.onFrame(emptyList(), 580L, 1.0f, cfg, w, h)
        assertEquals(Event.Button(HidButton.LEFT, false), cb.buttons().last())
    }
}
