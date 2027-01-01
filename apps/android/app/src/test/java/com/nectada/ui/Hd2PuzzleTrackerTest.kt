package com.nectada.ui

import com.nectada.net.StratagemDir
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class Hd2PuzzleTrackerTest {

    @Test
    fun advanceHd2PuzzleCompletesSequenceStepByStep() {
        // Reinforce: ↑ ↓ → ← ↑
        val reinforce = listOf(
            StratagemDir.UP,
            StratagemDir.DOWN,
            StratagemDir.RIGHT,
            StratagemDir.LEFT,
            StratagemDir.UP
        )

        var matched = 0
        val step1 = advanceHd2Puzzle(reinforce, matched, StratagemDir.UP)
        assertEquals(1 to Hd2PuzzleStatus.MATCHING, step1)
        matched = step1.first

        val step2 = advanceHd2Puzzle(reinforce, matched, StratagemDir.DOWN)
        assertEquals(2 to Hd2PuzzleStatus.MATCHING, step2)
        matched = step2.first

        val step3 = advanceHd2Puzzle(reinforce, matched, StratagemDir.RIGHT)
        assertEquals(3 to Hd2PuzzleStatus.MATCHING, step3)
        matched = step3.first

        val step4 = advanceHd2Puzzle(reinforce, matched, StratagemDir.LEFT)
        assertEquals(4 to Hd2PuzzleStatus.MATCHING, step4)
        matched = step4.first

        val step5 = advanceHd2Puzzle(reinforce, matched, StratagemDir.UP)
        assertEquals(5 to Hd2PuzzleStatus.COMPLETED, step5)
    }

    @Test
    fun advanceHd2PuzzleResetsOnWrongArrowMidSequenceAndRecovers() {
        // Orbital Airburst Strike: → → →  /  Orbital Gas Strike: → → ↓ →
        val gasStrike = listOf(
            StratagemDir.RIGHT,
            StratagemDir.RIGHT,
            StratagemDir.DOWN,
            StratagemDir.RIGHT
        )

        // Wrong on very first arrow
        assertEquals(0 to Hd2PuzzleStatus.ERROR, advanceHd2Puzzle(gasStrike, 0, StratagemDir.UP))

        // Match first two arrows
        val s1 = advanceHd2Puzzle(gasStrike, 0, StratagemDir.RIGHT)
        assertEquals(1 to Hd2PuzzleStatus.MATCHING, s1)
        val s2 = advanceHd2Puzzle(gasStrike, s1.first, StratagemDir.RIGHT)
        assertEquals(2 to Hd2PuzzleStatus.MATCHING, s2)

        // Mistype third arrow -> immediate reset to 0 with ERROR
        val wrong = advanceHd2Puzzle(gasStrike, s2.first, StratagemDir.LEFT)
        assertEquals(0 to Hd2PuzzleStatus.ERROR, wrong)

        // Restart cleanly from index 0 and finish
        val r1 = advanceHd2Puzzle(gasStrike, wrong.first, StratagemDir.RIGHT)
        val r2 = advanceHd2Puzzle(gasStrike, r1.first, StratagemDir.RIGHT)
        val r3 = advanceHd2Puzzle(gasStrike, r2.first, StratagemDir.DOWN)
        val r4 = advanceHd2Puzzle(gasStrike, r3.first, StratagemDir.RIGHT)
        assertEquals(4 to Hd2PuzzleStatus.COMPLETED, r4)
    }

    @Test
    fun advanceHd2PuzzleHandlesEmptySingleElementAndOutOfRangeIndex() {
        assertEquals(0 to Hd2PuzzleStatus.IDLE, advanceHd2Puzzle(emptyList(), 0, StratagemDir.UP))
        assertEquals(0 to Hd2PuzzleStatus.IDLE, advanceHd2Puzzle(emptyList(), 3, StratagemDir.DOWN))

        val single = listOf(StratagemDir.LEFT)
        assertEquals(1 to Hd2PuzzleStatus.COMPLETED, advanceHd2Puzzle(single, 0, StratagemDir.LEFT))
        assertEquals(0 to Hd2PuzzleStatus.ERROR, advanceHd2Puzzle(single, 0, StratagemDir.RIGHT))

        // Out-of-bounds matched index safely restarts from index 0 instead of throwing
        val seq = listOf(StratagemDir.UP, StratagemDir.DOWN)
        assertEquals(1 to Hd2PuzzleStatus.MATCHING, advanceHd2Puzzle(seq, seq.size, StratagemDir.UP))
        assertEquals(0 to Hd2PuzzleStatus.ERROR, advanceHd2Puzzle(seq, -1, StratagemDir.DOWN))

        val defaultProgress = Hd2PuzzleProgress()
        assertNull(defaultProgress.targetId)
        assertEquals(0, defaultProgress.matchedCount)
        assertEquals(Hd2PuzzleStatus.IDLE, defaultProgress.status)
    }

    @Test
    fun hd2DirToScancodeMatchesRustSet1ScancodesForArrowsAndWasd() {
        // Arrow keys (extended = true)
        assertEquals(0x48 to true, hd2DirToScancode(StratagemDir.UP, useArrows = true))
        assertEquals(0x50 to true, hd2DirToScancode(StratagemDir.DOWN, useArrows = true))
        assertEquals(0x4B to true, hd2DirToScancode(StratagemDir.LEFT, useArrows = true))
        assertEquals(0x4D to true, hd2DirToScancode(StratagemDir.RIGHT, useArrows = true))

        // WASD keys (extended = false)
        assertEquals(0x11 to false, hd2DirToScancode(StratagemDir.UP, useArrows = false))
        assertEquals(0x1F to false, hd2DirToScancode(StratagemDir.DOWN, useArrows = false))
        assertEquals(0x1E to false, hd2DirToScancode(StratagemDir.LEFT, useArrows = false))
        assertEquals(0x20 to false, hd2DirToScancode(StratagemDir.RIGHT, useArrows = false))
    }
}
