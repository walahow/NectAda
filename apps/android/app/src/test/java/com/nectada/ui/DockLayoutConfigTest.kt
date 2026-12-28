package com.nectada.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class DockLayoutConfigTest {

    @Test
    fun roundtripSerializationPreservesCustomOrderSplitsAndVisibility() {
        val custom = DockLayoutConfig()
            .swapPortrait(DockSectionId.MEDIA, DockSectionId.MACROS)
            .swapLandscape(DockSectionId.CLIPBOARD, DockSectionId.TOGGLES)
            .resizePortraitPair(DockSectionId.MACROS, DockSectionId.CLIPBOARD, 0.2f)
            .resizeLandscapeRowSplit(-0.15f)
            .resizeLandscapeTopColSplit(0.12f)
            .resizeLandscapeBottomColSplit(-0.10f)
            .toggleVisibility(DockSectionId.CLIPBOARD)

        val encoded = DockLayoutStore.encode(custom)
        val decoded = DockLayoutStore.decode(encoded)

        assertEquals(custom.portraitOrder, decoded.portraitOrder)
        assertEquals(custom.landscapeSlots, decoded.landscapeSlots)
        assertEquals(custom.landscapeRowSplit, decoded.landscapeRowSplit, 1e-4f)
        assertEquals(custom.landscapeTopColSplit, decoded.landscapeTopColSplit, 1e-4f)
        assertEquals(custom.landscapeBottomColSplit, decoded.landscapeBottomColSplit, 1e-4f)
        assertEquals(custom.hiddenSections, decoded.hiddenSections)
        assertEquals(
            custom.portraitWeight(DockSectionId.MACROS),
            decoded.portraitWeight(DockSectionId.MACROS),
            1e-4f
        )
    }

    @Test
    fun resizePortraitPairPreservesPairSumAndClampsBounds() {
        val initial = DockLayoutConfig()
        val sumBefore =
            initial.portraitWeight(DockSectionId.MEDIA) + initial.portraitWeight(DockSectionId.CLIPBOARD)

        val grown = initial.resizePortraitPair(DockSectionId.MEDIA, DockSectionId.CLIPBOARD, 0.25f)
        val sumAfter =
            grown.portraitWeight(DockSectionId.MEDIA) + grown.portraitWeight(DockSectionId.CLIPBOARD)

        assertEquals(sumBefore, sumAfter, 1e-4f)
        assertTrue(grown.portraitWeight(DockSectionId.MEDIA) > initial.portraitWeight(DockSectionId.MEDIA))
        assertEquals(
            initial.portraitWeight(DockSectionId.TOGGLES),
            grown.portraitWeight(DockSectionId.TOGGLES),
            1e-4f
        )

        val extreme = initial.resizePortraitPair(DockSectionId.MEDIA, DockSectionId.CLIPBOARD, 10.0f)
        assertTrue(extreme.portraitWeight(DockSectionId.CLIPBOARD) >= DockLayoutConfig.MIN_PORTRAIT_WEIGHT - 1e-4f)
    }

    @Test
    fun sanitizePreventsHidingLastVisibleSectionAndClampsInvalidInputs() {
        var cfg = DockLayoutConfig()
        cfg = cfg.toggleVisibility(DockSectionId.MEDIA)
        cfg = cfg.toggleVisibility(DockSectionId.CLIPBOARD)
        cfg = cfg.toggleVisibility(DockSectionId.TOGGLES)
        // Attempting to hide the final remaining section must be refused.
        cfg = cfg.toggleVisibility(DockSectionId.MACROS)

        assertEquals(listOf(DockSectionId.MACROS), cfg.visiblePortraitSections())
        assertFalse(DockSectionId.MACROS in cfg.hiddenSections)

        val broken = DockLayoutConfig(
            portraitOrder = listOf(DockSectionId.MEDIA),
            landscapeSlots = emptyList(),
            landscapeRowSplit = 99f,
            landscapeTopColSplit = -5f,
            landscapeBottomColSplit = Float.NaN,
            hiddenSections = DockSectionId.entries.toSet()
        ).sanitized()

        assertEquals(4, broken.portraitOrder.size)
        assertEquals(4, broken.landscapeSlots.size)
        assertEquals(DockLayoutConfig.MAX_LANDSCAPE_SPLIT, broken.landscapeRowSplit, 1e-4f)
        assertEquals(DockLayoutConfig.MIN_LANDSCAPE_SPLIT, broken.landscapeTopColSplit, 1e-4f)
        assertEquals(DockLayoutConfig.DEFAULT_LANDSCAPE_BOTTOM_COL_SPLIT, broken.landscapeBottomColSplit, 1e-4f)
        assertTrue(broken.visiblePortraitSections().isNotEmpty())
    }
}
