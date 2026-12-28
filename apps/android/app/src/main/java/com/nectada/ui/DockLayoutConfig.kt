package com.nectada.ui

import android.content.Context
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json

@Serializable
enum class DockSectionId(val label: String) {
    MEDIA("MEDIA"),
    CLIPBOARD("CLIPBOARD"),
    TOGGLES("TOGGLES"),
    MACROS("MACROS")
}

@Serializable
data class DockLayoutConfig(
    val portraitOrder: List<DockSectionId> = DEFAULT_ORDER,
    val portraitWeights: Map<DockSectionId, Float> = DEFAULT_PORTRAIT_WEIGHTS,
    val landscapeSlots: List<DockSectionId> = DEFAULT_ORDER,
    val landscapeRowSplit: Float = DEFAULT_LANDSCAPE_ROW_SPLIT,
    val landscapeTopColSplit: Float = DEFAULT_LANDSCAPE_TOP_COL_SPLIT,
    val landscapeBottomColSplit: Float = DEFAULT_LANDSCAPE_BOTTOM_COL_SPLIT,
    val hiddenSections: Set<DockSectionId> = emptySet()
) {
    fun visiblePortraitSections(): List<DockSectionId> =
        portraitOrder.filter { it !in hiddenSections }.ifEmpty { listOf(DockSectionId.MACROS) }

    fun visibleLandscapeTopRow(): List<DockSectionId> =
        landscapeSlots.take(2).filter { it !in hiddenSections }

    fun visibleLandscapeBottomRow(): List<DockSectionId> =
        landscapeSlots.drop(2).take(2).filter { it !in hiddenSections }

    fun portraitWeight(id: DockSectionId): Float =
        (portraitWeights[id] ?: DEFAULT_PORTRAIT_WEIGHTS[id] ?: 1f)
            .coerceIn(MIN_PORTRAIT_WEIGHT, MAX_PORTRAIT_WEIGHT)

    fun sanitized(): DockLayoutConfig {
        val cleanPortrait = normalizeOrder(portraitOrder)
        val cleanLandscape = normalizeOrder(landscapeSlots)
        val cleanWeights = DockSectionId.entries.associateWith { id ->
            val raw = portraitWeights[id] ?: DEFAULT_PORTRAIT_WEIGHTS[id] ?: 1f
            if (raw.isFinite()) raw.coerceIn(MIN_PORTRAIT_WEIGHT, MAX_PORTRAIT_WEIGHT) else 1f
        }
        // Always keep at least one section visible.
        val cleanHidden = if (hiddenSections.size >= DockSectionId.entries.size) {
            hiddenSections - cleanPortrait.first()
        } else {
            hiddenSections
        }
        return copy(
            portraitOrder = cleanPortrait,
            portraitWeights = cleanWeights,
            landscapeSlots = cleanLandscape,
            landscapeRowSplit = sanitizeSplit(landscapeRowSplit, DEFAULT_LANDSCAPE_ROW_SPLIT),
            landscapeTopColSplit = sanitizeSplit(landscapeTopColSplit, DEFAULT_LANDSCAPE_TOP_COL_SPLIT),
            landscapeBottomColSplit = sanitizeSplit(landscapeBottomColSplit, DEFAULT_LANDSCAPE_BOTTOM_COL_SPLIT),
            hiddenSections = cleanHidden
        )
    }

    fun swapPortrait(a: DockSectionId, b: DockSectionId): DockLayoutConfig {
        if (a == b) return this
        val next = portraitOrder.toMutableList()
        val ia = next.indexOf(a)
        val ib = next.indexOf(b)
        if (ia < 0 || ib < 0) return this
        next[ia] = b
        next[ib] = a
        return copy(portraitOrder = next).sanitized()
    }

    fun swapLandscape(a: DockSectionId, b: DockSectionId): DockLayoutConfig {
        if (a == b) return this
        val next = landscapeSlots.toMutableList()
        val ia = next.indexOf(a)
        val ib = next.indexOf(b)
        if (ia < 0 || ib < 0) return this
        next[ia] = b
        next[ib] = a
        return copy(landscapeSlots = next).sanitized()
    }

    /**
     * Adjusts the relative weights of two adjacent Portrait sections symmetrically so dragging
     * the divider between them never shifts any other section in the column.
     */
    fun resizePortraitPair(
        upper: DockSectionId,
        lower: DockSectionId,
        deltaFractionOfPair: Float
    ): DockLayoutConfig {
        if (upper == lower || !deltaFractionOfPair.isFinite()) return this
        val wUpper = portraitWeight(upper)
        val wLower = portraitWeight(lower)
        val pairSum = wUpper + wLower
        val minW = MIN_PORTRAIT_WEIGHT.coerceAtMost(pairSum * 0.35f)
        val maxW = (pairSum - minW).coerceAtMost(MAX_PORTRAIT_WEIGHT)
        val desiredUpper = (wUpper + deltaFractionOfPair * pairSum).coerceIn(minW, maxW)
        val desiredLower = (pairSum - desiredUpper).coerceIn(MIN_PORTRAIT_WEIGHT, MAX_PORTRAIT_WEIGHT)
        val nextWeights = portraitWeights.toMutableMap()
        nextWeights[upper] = desiredUpper
        nextWeights[lower] = desiredLower
        return copy(portraitWeights = nextWeights).sanitized()
    }

    fun resizeLandscapeRowSplit(deltaFraction: Float): DockLayoutConfig {
        if (!deltaFraction.isFinite()) return this
        return copy(
            landscapeRowSplit = (landscapeRowSplit + deltaFraction)
                .coerceIn(MIN_LANDSCAPE_SPLIT, MAX_LANDSCAPE_SPLIT)
        )
    }

    fun resizeLandscapeTopColSplit(deltaFraction: Float): DockLayoutConfig {
        if (!deltaFraction.isFinite()) return this
        return copy(
            landscapeTopColSplit = (landscapeTopColSplit + deltaFraction)
                .coerceIn(MIN_LANDSCAPE_SPLIT, MAX_LANDSCAPE_SPLIT)
        )
    }

    fun resizeLandscapeBottomColSplit(deltaFraction: Float): DockLayoutConfig {
        if (!deltaFraction.isFinite()) return this
        return copy(
            landscapeBottomColSplit = (landscapeBottomColSplit + deltaFraction)
                .coerceIn(MIN_LANDSCAPE_SPLIT, MAX_LANDSCAPE_SPLIT)
        )
    }

    fun toggleVisibility(id: DockSectionId): DockLayoutConfig {
        val next = if (id in hiddenSections) {
            hiddenSections - id
        } else {
            val visibleCount = DockSectionId.entries.size - hiddenSections.size
            if (visibleCount <= 1) return this
            hiddenSections + id
        }
        return copy(hiddenSections = next).sanitized()
    }

    companion object {
        const val MIN_PORTRAIT_WEIGHT = 0.45f
        const val MAX_PORTRAIT_WEIGHT = 3.0f
        const val MIN_LANDSCAPE_SPLIT = 0.24f
        const val MAX_LANDSCAPE_SPLIT = 0.76f
        const val DEFAULT_LANDSCAPE_ROW_SPLIT = 0.51f
        const val DEFAULT_LANDSCAPE_TOP_COL_SPLIT = 0.535f
        const val DEFAULT_LANDSCAPE_BOTTOM_COL_SPLIT = 0.56f

        val DEFAULT_ORDER: List<DockSectionId> = listOf(
            DockSectionId.MEDIA,
            DockSectionId.CLIPBOARD,
            DockSectionId.TOGGLES,
            DockSectionId.MACROS
        )

        val DEFAULT_PORTRAIT_WEIGHTS: Map<DockSectionId, Float> = mapOf(
            DockSectionId.MEDIA to 0.95f,
            DockSectionId.CLIPBOARD to 0.85f,
            DockSectionId.TOGGLES to 1.25f,
            DockSectionId.MACROS to 1.15f
        )

        private fun normalizeOrder(raw: List<DockSectionId>): List<DockSectionId> {
            val out = LinkedHashSet<DockSectionId>(4)
            raw.forEach { out.add(it) }
            DEFAULT_ORDER.forEach { out.add(it) }
            return out.toList()
        }

        private fun sanitizeSplit(raw: Float, fallback: Float): Float =
            if (raw.isFinite()) raw.coerceIn(MIN_LANDSCAPE_SPLIT, MAX_LANDSCAPE_SPLIT) else fallback
    }
}

object DockLayoutStore {
    private const val PREFS_NAME = "nectada_dock_layout_prefs"
    private const val KEY_LAYOUT_JSON = "layout_v1"

    private val json = Json {
        ignoreUnknownKeys = true
        encodeDefaults = true
    }

    fun encode(config: DockLayoutConfig): String = json.encodeToString(config.sanitized())

    fun decode(raw: String?): DockLayoutConfig {
        if (raw.isNullOrBlank()) return DockLayoutConfig()
        return runCatching { json.decodeFromString<DockLayoutConfig>(raw).sanitized() }
            .getOrElse { DockLayoutConfig() }
    }

    fun load(context: Context): DockLayoutConfig {
        val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        return decode(prefs.getString(KEY_LAYOUT_JSON, null))
    }

    fun save(context: Context, config: DockLayoutConfig) {
        val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        prefs.edit().putString(KEY_LAYOUT_JSON, encode(config)).apply()
    }

    fun reset(context: Context): DockLayoutConfig {
        val defaults = DockLayoutConfig()
        save(context, defaults)
        return defaults
    }
}
