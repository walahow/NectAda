package com.nectada.ui

import android.content.Context
import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.nectada.net.StratagemDir
import com.nectada.service.LinkUiState
import kotlinx.coroutines.delay

private const val LCTRL_SCAN = 0x1D
private const val LCTRL_EXTENDED = false
private const val MAX_ARROW_TRAIL = 10

enum class Hd2PuzzleStatus {
    IDLE,
    MATCHING,
    ERROR,
    COMPLETED
}

data class Hd2PuzzleProgress(
    val targetId: String? = null,
    val matchedCount: Int = 0,
    val status: Hd2PuzzleStatus = Hd2PuzzleStatus.IDLE
)

/**
 * Pure-Kotlin Helldivers 2 stratagem input puzzle tracker.
 * Advances [currentMatched] when [input] matches the next expected arrow in [sequence],
 * completes when the full sequence matches, or immediately resets to `0 to ERROR` on any
 * mistyped arrow — matching Helldivers 2's authentic in-game stratagem puzzle behavior.
 */
fun advanceHd2Puzzle(
    sequence: List<StratagemDir>,
    currentMatched: Int,
    input: StratagemDir
): Pair<Int, Hd2PuzzleStatus> {
    if (sequence.isEmpty()) return 0 to Hd2PuzzleStatus.IDLE
    val idx = if (currentMatched in sequence.indices) currentMatched else 0
    return if (sequence[idx] == input) {
        val next = idx + 1
        if (next >= sequence.size) {
            sequence.size to Hd2PuzzleStatus.COMPLETED
        } else {
            next to Hd2PuzzleStatus.MATCHING
        }
    } else {
        0 to Hd2PuzzleStatus.ERROR
    }
}

/**
 * Maps a [StratagemDir] to its US QWERTY Set-1 hardware scancode pair `(scan, extended)`,
 * mirroring `stratagem_dir_scancode` in `crates/nectada-core/src/dock.rs`.
 */
fun hd2DirToScancode(dir: StratagemDir, useArrows: Boolean): Pair<Int, Boolean> =
    if (useArrows) {
        when (dir) {
            StratagemDir.UP -> 0x48 to true
            StratagemDir.DOWN -> 0x50 to true
            StratagemDir.LEFT -> 0x4B to true
            StratagemDir.RIGHT -> 0x4D to true
        }
    } else {
        when (dir) {
            StratagemDir.UP -> 0x11 to false    // W
            StratagemDir.DOWN -> 0x1F to false  // S
            StratagemDir.LEFT -> 0x1E to false  // A
            StratagemDir.RIGHT -> 0x20 to false // D
        }
    }

private fun StratagemDir.arrowGlyph(): String = when (this) {
    StratagemDir.UP -> "↑"
    StratagemDir.DOWN -> "↓"
    StratagemDir.LEFT -> "←"
    StratagemDir.RIGHT -> "→"
}

private fun StratagemDir.wasdGlyph(): String = when (this) {
    StratagemDir.UP -> "W"
    StratagemDir.DOWN -> "S"
    StratagemDir.LEFT -> "A"
    StratagemDir.RIGHT -> "D"
}

private object Hd2OledPalette {
    val Canvas = DockDarkColors.Canvas
    val CardSurface = DockDarkColors.CardSurface
    val CardHeader = DockDarkColors.CardHeader
    val SurfacePressed = DockDarkColors.SurfacePressed
    val Border = DockDarkColors.Border
    val OverflowLine = DockDarkColors.OverflowLine
    val InkStrong = DockDarkColors.InkStrong
    val InkPrimary = DockDarkColors.InkPrimary
    val InkMuted = DockDarkColors.InkMuted
    val InkDim = DockDarkColors.InkDim

    // Eye-friendly softened Helldivers 2 accents harmonized with DockDarkColors
    val Gold = DockDarkColors.Gold
    val GoldBorder = DockDarkColors.GoldBorder
    val GoldSurface = DockDarkColors.GoldSurface

    val Yellow = DockDarkColors.Yellow
    val YellowBorder = DockDarkColors.YellowBorder
    val YellowSurface = DockDarkColors.YellowSurface

    val Strike = Color(0xFFD67164)
    val StrikeBorder = Color(0xFF56302B)
    val StrikeSurface = Color(0xFF1A1110)

    val Cyan = DockDarkColors.Cyan
    val CyanBorder = DockDarkColors.CyanBorder
    val CyanSurface = DockDarkColors.CyanSurface

    val DefenseGreen = Color(0xFF6B9C57)
    val DefenseBorder = Color(0xFF2F4A26)
    val DefenseSurface = Color(0xFF10180E)

    val LiveGreen = DockDarkColors.LiveGreen
    val LiveBorder = DockDarkColors.LiveBorder
    val LiveSurface = DockDarkColors.LiveSurface
}

private data class CategoryTheme(
    val accent: Color,
    val border: Color,
    val activeSurface: Color
)

private fun categoryTheme(category: Hd2Category): CategoryTheme = when (category) {
    Hd2Category.MISSION -> CategoryTheme(Hd2OledPalette.Gold, Hd2OledPalette.GoldBorder, Hd2OledPalette.GoldSurface)
    Hd2Category.ORBITAL, Hd2Category.EAGLE, Hd2Category.BUZZARD ->
        CategoryTheme(Hd2OledPalette.Strike, Hd2OledPalette.StrikeBorder, Hd2OledPalette.StrikeSurface)
    Hd2Category.SUPPORT -> CategoryTheme(Hd2OledPalette.Cyan, Hd2OledPalette.CyanBorder, Hd2OledPalette.CyanSurface)
    Hd2Category.DEFENSIVE -> CategoryTheme(Hd2OledPalette.DefenseGreen, Hd2OledPalette.DefenseBorder, Hd2OledPalette.DefenseSurface)
    Hd2Category.ALL -> CategoryTheme(Hd2OledPalette.Gold, Hd2OledPalette.GoldBorder, Hd2OledPalette.GoldSurface)
}

/**
 * Lightweight SharedPreferences store for the user's custom Helldivers 2 dock loadout (1..8 slots)
 * and directional key mode (WASD vs Arrow Keys).
 */
object Hd2LoadoutStore {
    private const val PREFS_NAME = "nectada_hd2_prefs"
    private const val KEY_LOADOUT = "loadout_ids"
    private const val KEY_USE_ARROWS = "use_arrows"

    fun loadLoadoutIds(context: Context): List<String> {
        val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        val raw = prefs.getString(KEY_LOADOUT, null) ?: return Hd2StratagemCatalog.defaultLoadoutIds
        val parsed = raw.split(",")
            .map { it.trim() }
            .filter { it.isNotEmpty() && Hd2StratagemCatalog.byId.containsKey(it) }
            .distinct()
            .take(Hd2StratagemCatalog.MAX_DOCK_SLOTS)
        return if (parsed.isNotEmpty()) parsed else Hd2StratagemCatalog.defaultLoadoutIds
    }

    fun saveLoadoutIds(context: Context, ids: List<String>) {
        val cleaned = ids
            .filter { Hd2StratagemCatalog.byId.containsKey(it) }
            .distinct()
            .take(Hd2StratagemCatalog.MAX_DOCK_SLOTS)
        context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            .edit()
            .putString(KEY_LOADOUT, cleaned.joinToString(","))
            .apply()
    }

    fun loadUseArrows(context: Context): Boolean {
        return context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            .getBoolean(KEY_USE_ARROWS, false)
    }

    fun saveUseArrows(context: Context, useArrows: Boolean) {
        context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            .edit()
            .putBoolean(KEY_USE_ARROWS, useArrows)
            .apply()
    }
}

@Composable
internal fun Hd2StratagemDeckSection(
    state: LinkUiState,
    isLandscape: Boolean,
    topBar: @Composable () -> Unit,
    loadout: List<Hd2StratagemDef>,
    useArrows: Boolean,
    manualPadMode: Boolean,
    activeStratagemId: String?,
    editing: Boolean,
    onCloseEditor: () -> Unit,
    onSaveLoadoutIds: (List<String>) -> Unit,
    onFireStratagem: (Hd2StratagemDef) -> Unit,
    onHidKey: (scan: Int, extended: Boolean, pressed: Boolean) -> Unit,
    onHidReleaseAll: () -> Unit,
    onActivity: () -> Unit
) {
    val curOnHidReleaseAll by rememberUpdatedState(onHidReleaseAll)

    // Always release any held LCTRL / arrow keys when leaving manual pad mode or exiting HD2 dock.
    DisposableEffect(manualPadMode) {
        onDispose {
            curOnHidReleaseAll()
        }
    }

    if (editing) {
        BackHandler(onBack = onCloseEditor)
        Hd2LoadoutEditorScreen(
            isLandscape = isLandscape,
            selectedIds = loadout.map { it.id },
            onSaveIds = onSaveLoadoutIds,
            onDone = onCloseEditor
        )
        return
    }

    val busy = activeStratagemId != null

    Column(
        modifier = Modifier.fillMaxSize(),
        verticalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        topBar()

        if (manualPadMode) {
            Hd2ManualArrowPadSection(
                linked = state.isLinked,
                isLandscape = isLandscape,
                loadout = loadout,
                useArrows = useArrows,
                onHidKey = onHidKey,
                onActivity = onActivity,
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f)
            )
        } else {
            Hd2FlexibleStratagemGrid(
                loadout = loadout,
                isLandscape = isLandscape,
                useArrows = useArrows,
                enabled = state.isLinked && !busy,
                activeStratagemId = activeStratagemId,
                onFireStratagem = { strat ->
                    onActivity()
                    onFireStratagem(strat)
                },
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f)
            )
        }
    }
}

@Composable
private fun Hd2ManualArrowPadSection(
    linked: Boolean,
    isLandscape: Boolean,
    loadout: List<Hd2StratagemDef>,
    useArrows: Boolean,
    onHidKey: (scan: Int, extended: Boolean, pressed: Boolean) -> Unit,
    onActivity: () -> Unit,
    modifier: Modifier = Modifier
) {
    val view = LocalView.current
    var progress by remember { mutableStateOf(Hd2PuzzleProgress()) }
    var freePrefix by remember { mutableStateOf<List<StratagemDir>>(emptyList()) }
    var autoMatchedId by remember { mutableStateOf<String?>(null) }
    var recentTrail by remember { mutableStateOf<List<StratagemDir>>(emptyList()) }
    var statusTick by remember { mutableIntStateOf(0) }
    var lctrlHeld by remember { mutableStateOf(false) }

    val pinnedStratagem = remember(loadout, progress.targetId) {
        loadout.firstOrNull { it.id == progress.targetId }
    }

    LaunchedEffect(loadout) {
        if (progress.targetId != null && loadout.none { it.id == progress.targetId }) {
            progress = Hd2PuzzleProgress()
        }
    }

    LaunchedEffect(linked) {
        if (!linked) {
            lctrlHeld = false
            freePrefix = emptyList()
        }
    }

    // Auto-clear COMPLETED (~900ms) or ERROR (~500ms) feedback so the player can immediately call another.
    LaunchedEffect(progress.status, statusTick) {
        when (progress.status) {
            Hd2PuzzleStatus.COMPLETED -> {
                delay(900L)
                progress = progress.copy(matchedCount = 0, status = Hd2PuzzleStatus.IDLE)
            }
            Hd2PuzzleStatus.ERROR -> {
                delay(500L)
                progress = progress.copy(matchedCount = 0, status = Hd2PuzzleStatus.IDLE)
            }
            else -> Unit
        }
    }

    LaunchedEffect(autoMatchedId, statusTick) {
        if (autoMatchedId != null) {
            delay(900L)
            autoMatchedId = null
        }
    }

    val expectedNextDir: StratagemDir? = remember(pinnedStratagem, progress) {
        val target = pinnedStratagem ?: return@remember null
        if (progress.status == Hd2PuzzleStatus.COMPLETED) return@remember null
        target.sequence.getOrNull(progress.matchedCount)
    }

    fun handleArrowInput(dir: StratagemDir) {
        recentTrail = (recentTrail + dir).takeLast(MAX_ARROW_TRAIL)
        val target = pinnedStratagem
        if (target != null) {
            val baseMatched = if (progress.status == Hd2PuzzleStatus.COMPLETED) 0 else progress.matchedCount
            val (nextCount, nextStatus) = advanceHd2Puzzle(target.sequence, baseMatched, dir)
            progress = progress.copy(matchedCount = nextCount, status = nextStatus)
            statusTick++
            when (nextStatus) {
                Hd2PuzzleStatus.COMPLETED -> view.performNectAdaConfirmHaptic()
                Hd2PuzzleStatus.ERROR -> view.performNectAdaRejectHaptic()
                else -> view.performNectAdaTapHaptic()
            }
        } else {
            val candidate = freePrefix + dir
            val completed = loadout.firstOrNull { it.sequence == candidate }
            if (completed != null) {
                autoMatchedId = completed.id
                freePrefix = emptyList()
                statusTick++
                view.performNectAdaConfirmHaptic()
            } else if (loadout.any { it.sequence.startsWithPrefix(candidate) }) {
                freePrefix = candidate
                autoMatchedId = null
                view.performNectAdaTapHaptic()
            } else {
                val single = listOf(dir)
                freePrefix = if (loadout.any { it.sequence.startsWithPrefix(single) }) single else emptyList()
                autoMatchedId = null
                view.performNectAdaTapHaptic()
            }
        }
    }

    val guidePane: @Composable (Modifier) -> Unit = { paneMod ->
        Hd2PuzzleGuidePane(
            loadout = loadout,
            useArrows = useArrows,
            progress = progress,
            freePrefix = freePrefix,
            autoMatchedId = autoMatchedId,
            recentTrail = recentTrail,
            onTogglePin = { strat ->
                onActivity()
                view.performNectAdaTapHaptic()
                freePrefix = emptyList()
                autoMatchedId = null
                progress = if (progress.targetId == strat.id) {
                    Hd2PuzzleProgress()
                } else {
                    Hd2PuzzleProgress(targetId = strat.id, matchedCount = 0, status = Hd2PuzzleStatus.IDLE)
                }
            },
            modifier = paneMod
        )
    }

    val padPane: @Composable (Modifier) -> Unit = { paneMod ->
        Hd2ManualDpadPane(
            linked = linked,
            useArrows = useArrows,
            lctrlHeld = lctrlHeld,
            expectedNextDir = expectedNextDir,
            onLctrlHeldChanged = { held ->
                lctrlHeld = held
                if (!held) {
                    freePrefix = emptyList()
                    if (progress.status == Hd2PuzzleStatus.MATCHING) {
                        progress = progress.copy(matchedCount = 0, status = Hd2PuzzleStatus.IDLE)
                    }
                }
            },
            onArrowPressed = ::handleArrowInput,
            onHidKey = onHidKey,
            onActivity = onActivity,
            modifier = paneMod
        )
    }

    Box(modifier = modifier.padding(5.dp)) {
        if (isLandscape) {
            Row(
                modifier = Modifier.fillMaxSize(),
                horizontalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                guidePane(
                    Modifier
                        .weight(0.46f)
                        .fillMaxHeight()
                )
                padPane(
                    Modifier
                        .weight(0.54f)
                        .fillMaxHeight()
                )
            }
        } else {
            Column(
                modifier = Modifier.fillMaxSize(),
                verticalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                guidePane(
                    Modifier
                        .fillMaxWidth()
                        .weight(0.44f)
                )
                padPane(
                    Modifier
                        .fillMaxWidth()
                        .weight(0.56f)
                )
            }
        }
    }
}

private fun List<StratagemDir>.startsWithPrefix(prefix: List<StratagemDir>): Boolean {
    if (prefix.isEmpty() || prefix.size > size) return false
    for (i in prefix.indices) {
        if (this[i] != prefix[i]) return false
    }
    return true
}

@Composable
private fun Hd2PuzzleGuidePane(
    loadout: List<Hd2StratagemDef>,
    useArrows: Boolean,
    progress: Hd2PuzzleProgress,
    freePrefix: List<StratagemDir>,
    autoMatchedId: String?,
    recentTrail: List<StratagemDir>,
    onTogglePin: (Hd2StratagemDef) -> Unit,
    modifier: Modifier = Modifier
) {
    val pinned = loadout.firstOrNull { it.id == progress.targetId }
    val headerLabel: String
    val headerColor: Color
    when {
        progress.status == Hd2PuzzleStatus.COMPLETED && pinned != null -> {
            headerLabel = "CALLED! · ${pinned.name.uppercase()}"
            headerColor = Hd2OledPalette.LiveGreen
        }
        progress.status == Hd2PuzzleStatus.ERROR && pinned != null -> {
            headerLabel = "MISSED · SEQUENCE RESET"
            headerColor = Hd2OledPalette.Yellow
        }
        autoMatchedId != null -> {
            val matchedName = loadout.firstOrNull { it.id == autoMatchedId }?.name?.uppercase() ?: "STRATAGEM"
            headerLabel = "CALLED! · $matchedName"
            headerColor = Hd2OledPalette.LiveGreen
        }
        pinned != null -> {
            headerLabel = "PINNED · TAP TO UNPIN"
            headerColor = Hd2OledPalette.Gold
        }
        else -> {
            headerLabel = "SEQUENCE GUIDE · TAP TO PIN"
            headerColor = Hd2OledPalette.InkPrimary
        }
    }

    val trailText = remember(recentTrail) {
        if (recentTrail.isEmpty()) "" else recentTrail.joinToString(" ") { it.arrowGlyph() }
    }

    val frameBorder = when {
        progress.status == Hd2PuzzleStatus.COMPLETED || autoMatchedId != null -> Hd2OledPalette.LiveBorder
        progress.status == Hd2PuzzleStatus.ERROR -> Hd2OledPalette.YellowBorder
        else -> Hd2OledPalette.Border
    }

    OledDraftingFrame(
        modifier = modifier,
        backgroundColor = Hd2OledPalette.CardSurface,
        borderColor = frameBorder,
        overflowColor = Hd2OledPalette.OverflowLine,
        longOverflow = 5.dp,
        shortOverflow = 2.dp
    ) {
        Box(
            modifier = Modifier
                .fillMaxSize()
                .bayerDither(
                    dotColor = Hd2OledPalette.Gold,
                    alpha = 0.04f,
                    fade = DitherFade.TOP_RIGHT
                )
        )

        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(8.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            // Compact status & live arrow trail header
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .border(1.dp, Hd2OledPalette.Border)
                    .background(Hd2OledPalette.CardHeader)
                    .padding(horizontal = 8.dp, vertical = 5.dp),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    text = headerLabel,
                    color = headerColor,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.Bold,
                    fontSize = 8.5.sp,
                    letterSpacing = 0.7.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f)
                )

                Text(
                    text = if (trailText.isNotEmpty()) {
                        trailText
                    } else if (useArrows) {
                        "ARROWS"
                    } else {
                        "WASD"
                    },
                    color = if (trailText.isNotEmpty()) Hd2OledPalette.Gold else Hd2OledPalette.InkMuted,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.Bold,
                    fontSize = 9.sp,
                    letterSpacing = 0.5.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Clip,
                    modifier = Modifier.padding(start = 6.dp)
                )
            }

            if (loadout.isEmpty()) {
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f),
                    contentAlignment = Alignment.Center
                ) {
                    Text(
                        text = "FREE-FORM ARROW PAD ACTIVE",
                        color = Hd2OledPalette.InkMuted,
                        fontFamily = FontFamily.Monospace,
                        fontSize = 9.5.sp,
                        letterSpacing = 0.8.sp
                    )
                }
            } else {
                LazyColumn(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f),
                    verticalArrangement = Arrangement.spacedBy(5.dp),
                    contentPadding = PaddingValues(bottom = 2.dp)
                ) {
                    items(loadout, key = { it.id }) { strat ->
                        val isPinned = progress.targetId == strat.id
                        val isAutoCompleted = progress.targetId == null && autoMatchedId == strat.id
                        val isAutoMatching = progress.targetId == null &&
                            freePrefix.isNotEmpty() &&
                            strat.sequence.startsWithPrefix(freePrefix)

                        val rowMatchedCount = when {
                            isPinned -> progress.matchedCount
                            isAutoCompleted -> strat.sequence.size
                            isAutoMatching -> freePrefix.size
                            else -> 0
                        }
                        val rowStatus = when {
                            isPinned -> progress.status
                            isAutoCompleted -> Hd2PuzzleStatus.COMPLETED
                            isAutoMatching -> Hd2PuzzleStatus.MATCHING
                            else -> Hd2PuzzleStatus.IDLE
                        }

                        Hd2PuzzleGuideRow(
                            stratagem = strat,
                            isPinned = isPinned,
                            dimmed = progress.targetId != null && !isPinned,
                            matchedCount = rowMatchedCount,
                            status = rowStatus,
                            onClick = { onTogglePin(strat) }
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun Hd2PuzzleGuideRow(
    stratagem: Hd2StratagemDef,
    isPinned: Boolean,
    dimmed: Boolean,
    matchedCount: Int,
    status: Hd2PuzzleStatus,
    onClick: () -> Unit
) {
    val theme = categoryTheme(stratagem.category)
    val rowBorder = when {
        status == Hd2PuzzleStatus.COMPLETED -> Hd2OledPalette.LiveGreen
        status == Hd2PuzzleStatus.ERROR -> Hd2OledPalette.Yellow
        isPinned -> theme.accent
        status == Hd2PuzzleStatus.MATCHING -> Hd2OledPalette.GoldBorder
        else -> Hd2OledPalette.Border
    }
    val rowBg = when {
        status == Hd2PuzzleStatus.COMPLETED -> Hd2OledPalette.LiveSurface
        status == Hd2PuzzleStatus.ERROR -> Hd2OledPalette.YellowSurface
        isPinned -> theme.activeSurface
        status == Hd2PuzzleStatus.MATCHING -> Hd2OledPalette.GoldSurface
        else -> Hd2OledPalette.Canvas
    }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .graphicsLayer { alpha = if (dimmed) 0.45f else 1f }
            .border(if (isPinned || status != Hd2PuzzleStatus.IDLE) 1.5.dp else 1.dp, rowBorder)
            .background(rowBg)
            .clickable(onClick = onClick)
            .padding(horizontal = 8.dp, vertical = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Image(
            painter = painterResource(id = stratagem.iconRes),
            contentDescription = stratagem.name,
            modifier = Modifier.size(30.dp)
        )

        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(4.dp)
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    text = stratagem.name.uppercase(),
                    color = Hd2OledPalette.InkStrong,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.Bold,
                    fontSize = 9.5.sp,
                    letterSpacing = 0.6.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f)
                )

                val badgeText = when {
                    status == Hd2PuzzleStatus.COMPLETED -> "CALLED!"
                    status == Hd2PuzzleStatus.ERROR -> "RESET"
                    isPinned -> "PIN"
                    else -> null
                }
                if (badgeText != null) {
                    val badgeColor = when (status) {
                        Hd2PuzzleStatus.COMPLETED -> Hd2OledPalette.LiveGreen
                        Hd2PuzzleStatus.ERROR -> Hd2OledPalette.Yellow
                        else -> theme.accent
                    }
                    Text(
                        text = badgeText,
                        color = badgeColor,
                        fontFamily = FontFamily.Monospace,
                        fontWeight = FontWeight.Bold,
                        fontSize = 8.sp,
                        letterSpacing = 0.7.sp,
                        modifier = Modifier.padding(start = 6.dp)
                    )
                }
            }

            // Individual arrow sequence tokens that light up step-by-step
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(3.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                stratagem.sequence.forEachIndexed { idx, dir ->
                    val completedAll = status == Hd2PuzzleStatus.COMPLETED
                    val isMatched = completedAll || idx < matchedCount
                    val isNext = isPinned && status != Hd2PuzzleStatus.COMPLETED && idx == matchedCount
                    val isErrFlash = status == Hd2PuzzleStatus.ERROR

                    val tokenBorder = when {
                        completedAll -> Hd2OledPalette.LiveGreen
                        isErrFlash -> Hd2OledPalette.Yellow
                        isMatched -> Hd2OledPalette.Gold
                        isNext -> theme.accent
                        else -> Hd2OledPalette.Border
                    }
                    val tokenBg = when {
                        completedAll -> Hd2OledPalette.LiveSurface
                        isErrFlash -> Hd2OledPalette.YellowSurface
                        isMatched -> Hd2OledPalette.GoldSurface
                        else -> Hd2OledPalette.CardSurface
                    }
                    val tokenInk = when {
                        completedAll -> Hd2OledPalette.LiveGreen
                        isErrFlash -> Hd2OledPalette.Yellow
                        isMatched -> Hd2OledPalette.Gold
                        isNext -> Hd2OledPalette.InkStrong
                        else -> theme.accent.copy(alpha = 0.80f)
                    }

                    Box(
                        modifier = Modifier
                            .border(1.dp, tokenBorder)
                            .background(tokenBg)
                            .padding(horizontal = 5.dp, vertical = 1.dp),
                        contentAlignment = Alignment.Center
                    ) {
                        Text(
                            text = dir.arrowGlyph(),
                            color = tokenInk,
                            fontFamily = FontFamily.Monospace,
                            fontWeight = FontWeight.Bold,
                            fontSize = 10.sp,
                            maxLines = 1
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun Hd2ManualDpadPane(
    linked: Boolean,
    useArrows: Boolean,
    lctrlHeld: Boolean,
    expectedNextDir: StratagemDir?,
    onLctrlHeldChanged: (Boolean) -> Unit,
    onArrowPressed: (StratagemDir) -> Unit,
    onHidKey: (scan: Int, extended: Boolean, pressed: Boolean) -> Unit,
    onActivity: () -> Unit,
    modifier: Modifier = Modifier
) {
    OledDraftingFrame(
        modifier = modifier,
        backgroundColor = Hd2OledPalette.CardSurface,
        borderColor = if (lctrlHeld) Hd2OledPalette.LiveBorder else Hd2OledPalette.Border,
        overflowColor = if (lctrlHeld) Hd2OledPalette.LiveGreen else Hd2OledPalette.OverflowLine,
        longOverflow = 5.dp,
        shortOverflow = 2.dp
    ) {
        Box(
            modifier = Modifier
                .fillMaxSize()
                .bayerDither(
                    dotColor = Hd2OledPalette.InkMuted,
                    alpha = 0.06f,
                    fade = DitherFade.BOTTOM_RIGHT
                )
        )

        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            // Responsive HOLD LCTRL tactical bar (or hold Left Ctrl on PC keyboard)
            Hd2HoldLctrlButton(
                enabled = linked,
                useArrows = useArrows,
                held = lctrlHeld,
                onHeldChange = { down ->
                    onLctrlHeldChanged(down)
                    onHidKey(LCTRL_SCAN, LCTRL_EXTENDED, down)
                },
                onActivity = onActivity,
                modifier = Modifier
                    .fillMaxWidth()
                    .height(44.dp)
            )

            // Big ergonomic inverted-T 4-direction arrow pad
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                // Top row: [spacer, UP, spacer] aligned straight above DOWN
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f),
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    Spacer(modifier = Modifier.weight(1f))
                    Hd2ArrowPadKey(
                        dir = StratagemDir.UP,
                        enabled = linked,
                        useArrows = useArrows,
                        hinted = expectedNextDir == StratagemDir.UP,
                        onHidKey = onHidKey,
                        onArrowPressed = onArrowPressed,
                        onActivity = onActivity,
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxHeight()
                    )
                    Spacer(modifier = Modifier.weight(1f))
                }

                // Bottom row: [LEFT, DOWN, RIGHT]
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f),
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    Hd2ArrowPadKey(
                        dir = StratagemDir.LEFT,
                        enabled = linked,
                        useArrows = useArrows,
                        hinted = expectedNextDir == StratagemDir.LEFT,
                        onHidKey = onHidKey,
                        onArrowPressed = onArrowPressed,
                        onActivity = onActivity,
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxHeight()
                    )
                    Hd2ArrowPadKey(
                        dir = StratagemDir.DOWN,
                        enabled = linked,
                        useArrows = useArrows,
                        hinted = expectedNextDir == StratagemDir.DOWN,
                        onHidKey = onHidKey,
                        onArrowPressed = onArrowPressed,
                        onActivity = onActivity,
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxHeight()
                    )
                    Hd2ArrowPadKey(
                        dir = StratagemDir.RIGHT,
                        enabled = linked,
                        useArrows = useArrows,
                        hinted = expectedNextDir == StratagemDir.RIGHT,
                        onHidKey = onHidKey,
                        onArrowPressed = onArrowPressed,
                        onActivity = onActivity,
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
private fun Hd2HoldLctrlButton(
    enabled: Boolean,
    useArrows: Boolean,
    held: Boolean,
    onHeldChange: (Boolean) -> Unit,
    onActivity: () -> Unit,
    modifier: Modifier = Modifier
) {
    val view = LocalView.current
    val curEnabled by rememberUpdatedState(enabled)
    val curOnHeldChange by rememberUpdatedState(onHeldChange)
    val curOnActivity by rememberUpdatedState(onActivity)

    val scale by animateFloatAsState(
        targetValue = if (held) 0.98f else 1f,
        animationSpec = tween(durationMillis = 45),
        label = "hd2LctrlScale"
    )

    val borderColor = when {
        !enabled -> Hd2OledPalette.Border
        held -> Hd2OledPalette.LiveGreen
        else -> Hd2OledPalette.GoldBorder
    }
    val bgColor = when {
        !enabled -> Hd2OledPalette.Canvas
        held -> Hd2OledPalette.LiveSurface
        else -> Hd2OledPalette.GoldSurface
    }
    val labelColor = when {
        !enabled -> Hd2OledPalette.InkDim
        held -> Hd2OledPalette.LiveGreen
        else -> Hd2OledPalette.Gold
    }

    Box(
        modifier = modifier
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
            }
            .border(if (held) 1.5.dp else 1.dp, borderColor)
            .background(bgColor)
            .pointerInput(enabled) {
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    down.consume()
                    if (!curEnabled) {
                        view.performNectAdaRejectHaptic()
                        waitForUpOrCancellation()
                        return@awaitEachGesture
                    }
                    curOnActivity()
                    view.performNectAdaTapHaptic()
                    curOnHeldChange(true)
                    try {
                        waitForUpOrCancellation()
                    } finally {
                        curOnHeldChange(false)
                    }
                }
            }
            .padding(horizontal = 12.dp),
        contentAlignment = Alignment.Center
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(
                text = when {
                    !enabled -> "HOLD LCTRL · LINK STANDBY"
                    held -> "● LCTRL HELD — PUNCH ARROWS"
                    else -> "HOLD LCTRL  ·  OR HOLD PC CTRL"
                },
                color = labelColor,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.Bold,
                fontSize = 10.sp,
                letterSpacing = 0.9.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f)
            )
            Box(
                modifier = Modifier
                    .border(1.dp, if (held) Hd2OledPalette.LiveBorder else Hd2OledPalette.Border)
                    .background(Hd2OledPalette.Canvas)
                    .padding(horizontal = 6.dp, vertical = 2.dp)
            ) {
                Text(
                    text = if (useArrows) "ARROWS" else "WASD",
                    color = if (held) Hd2OledPalette.LiveGreen else Hd2OledPalette.InkPrimary,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.Bold,
                    fontSize = 8.sp,
                    letterSpacing = 0.7.sp
                )
            }
        }
    }
}

@Composable
private fun Hd2ArrowPadKey(
    dir: StratagemDir,
    enabled: Boolean,
    useArrows: Boolean,
    hinted: Boolean,
    onHidKey: (scan: Int, extended: Boolean, pressed: Boolean) -> Unit,
    onArrowPressed: (StratagemDir) -> Unit,
    onActivity: () -> Unit,
    modifier: Modifier = Modifier
) {
    val view = LocalView.current
    var pressed by remember { mutableStateOf(false) }

    val curEnabled by rememberUpdatedState(enabled)
    val curUseArrows by rememberUpdatedState(useArrows)
    val curOnHidKey by rememberUpdatedState(onHidKey)
    val curOnArrowPressed by rememberUpdatedState(onArrowPressed)
    val curOnActivity by rememberUpdatedState(onActivity)

    val scale by animateFloatAsState(
        targetValue = if (pressed) 0.94f else 1f,
        animationSpec = tween(durationMillis = 45),
        label = "hd2ArrowScale"
    )

    val borderColor = when {
        !enabled -> Hd2OledPalette.Border
        pressed -> Hd2OledPalette.Gold
        hinted -> Hd2OledPalette.GoldBorder
        else -> Hd2OledPalette.OverflowLine
    }
    val bgColor = when {
        !enabled -> Hd2OledPalette.Canvas
        pressed -> Hd2OledPalette.GoldSurface
        hinted -> Hd2OledPalette.CardHeader
        else -> Hd2OledPalette.Canvas
    }
    val arrowColor = when {
        !enabled -> Hd2OledPalette.InkDim
        pressed -> Hd2OledPalette.Gold
        else -> Hd2OledPalette.InkStrong
    }

    Box(
        modifier = modifier
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
            }
            .border(if (pressed || hinted) 1.5.dp else 1.dp, borderColor)
            .background(bgColor)
            .pointerInput(dir, enabled) {
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    down.consume()
                    if (!curEnabled) {
                        view.performNectAdaRejectHaptic()
                        waitForUpOrCancellation()
                        return@awaitEachGesture
                    }
                    val (scan, extended) = hd2DirToScancode(dir, curUseArrows)
                    pressed = true
                    curOnActivity()
                    curOnHidKey(scan, extended, true)
                    curOnArrowPressed(dir)
                    try {
                        waitForUpOrCancellation()
                    } finally {
                        pressed = false
                        curOnHidKey(scan, extended, false)
                    }
                }
            }
    ) {
        if (pressed || hinted) {
            Box(
                modifier = Modifier
                    .align(Alignment.TopCenter)
                    .fillMaxWidth()
                    .height(2.dp)
                    .background(if (pressed) Hd2OledPalette.Gold else Hd2OledPalette.GoldBorder)
            )
        }

        if (!useArrows) {
            Text(
                text = dir.wasdGlyph(),
                color = if (pressed) Hd2OledPalette.Gold else Hd2OledPalette.InkMuted,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.Bold,
                fontSize = 9.sp,
                letterSpacing = 0.6.sp,
                modifier = Modifier
                    .align(Alignment.TopEnd)
                    .padding(top = 5.dp, end = 7.dp)
            )
        }

        Text(
            text = dir.arrowGlyph(),
            color = arrowColor,
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.Black,
            fontSize = 30.sp,
            modifier = Modifier.align(Alignment.Center)
        )
    }
}

@Composable
private fun Hd2FlexibleStratagemGrid(
    loadout: List<Hd2StratagemDef>,
    isLandscape: Boolean,
    useArrows: Boolean,
    enabled: Boolean,
    activeStratagemId: String?,
    onFireStratagem: (Hd2StratagemDef) -> Unit,
    modifier: Modifier = Modifier
) {
    val count = loadout.size
    if (count == 0) {
        Box(modifier = modifier, contentAlignment = Alignment.Center) {
            Text(
                text = "TAP CHANGE STRATAGEM TO ADD LOADOUT (UP TO 8)",
                color = Hd2OledPalette.InkMuted,
                fontFamily = FontFamily.Monospace,
                fontSize = 10.5.sp,
                letterSpacing = 1.0.sp
            )
        }
        return
    }

    // Single stratagem: centered showcase card
    if (count == 1) {
        val strat = loadout[0]
        Box(
            modifier = modifier.padding(5.dp),
            contentAlignment = Alignment.Center
        ) {
            Hd2StratagemTile(
                stratagem = strat,
                horizontalCard = isLandscape,
                compact = false,
                useArrows = useArrows,
                enabled = enabled,
                transmitting = activeStratagemId == strat.id,
                onClick = { onFireStratagem(strat) },
                modifier = Modifier
                    .fillMaxWidth(if (isLandscape) 0.58f else 0.94f)
                    .fillMaxHeight(if (isLandscape) 0.88f else 0.52f)
            )
        }
        return
    }

    // Flexible row partitioning tuned for both landscape and portrait across 2..8 items:
    // Landscape: 2->[2], 3->[3], 4->[2,2], 5->[3,2], 6->[3,3], 7->[4,3], 8->[4,4]
    // Portrait:  2->[1,1], 3->[1,1,1], 4->[2,2], 5->[2,2,1], 6->[2,2,2], 7->[2,2,2,1], 8->[2,2,2,2]
    val rows: List<List<Hd2StratagemDef>> = remember(loadout, isLandscape) {
        if (isLandscape) {
            when (count) {
                2, 3 -> listOf(loadout)
                4 -> listOf(loadout.subList(0, 2), loadout.subList(2, 4))
                5 -> listOf(loadout.subList(0, 3), loadout.subList(3, 5))
                6 -> listOf(loadout.subList(0, 3), loadout.subList(3, 6))
                7 -> listOf(loadout.subList(0, 4), loadout.subList(4, 7))
                else -> listOf(loadout.subList(0, 4), loadout.subList(4, count))
            }
        } else {
            when (count) {
                2, 3 -> loadout.map { listOf(it) }
                else -> loadout.chunked(2)
            }
        }
    }

    val useCompact = (isLandscape && count >= 5) || (!isLandscape && count >= 6)
    val horizontalCard = (isLandscape && count <= 4 && count != 3) || (!isLandscape && count <= 3)

    Column(
        modifier = modifier.padding(5.dp),
        verticalArrangement = Arrangement.spacedBy(9.dp)
    ) {
        for (rowItems in rows) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f),
                horizontalArrangement = Arrangement.spacedBy(9.dp)
            ) {
                for (strat in rowItems) {
                    Hd2StratagemTile(
                        stratagem = strat,
                        horizontalCard = horizontalCard,
                        compact = useCompact,
                        useArrows = useArrows,
                        enabled = enabled,
                        transmitting = activeStratagemId == strat.id,
                        onClick = { onFireStratagem(strat) },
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
private fun Hd2StratagemTile(
    stratagem: Hd2StratagemDef,
    horizontalCard: Boolean,
    compact: Boolean,
    useArrows: Boolean,
    enabled: Boolean,
    transmitting: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier
) {
    val view = LocalView.current
    val interactionSource = remember { MutableInteractionSource() }
    val pressed by interactionSource.collectIsPressedAsState()
    val (pulsing, triggerPulse) = rememberTapPulse()
    val scale by animateFloatAsState(
        targetValue = if (pressed) 0.95f else 1f,
        animationSpec = tween(durationMillis = 55),
        label = "hd2TileScale"
    )
    val lit = transmitting || pressed || pulsing

    val theme = categoryTheme(stratagem.category)
    val borderColor = if (lit) theme.accent else theme.border
    val bgColor = if (lit) theme.activeSurface else Hd2OledPalette.CardSurface
    val overflowColor = if (lit) theme.accent else Hd2OledPalette.OverflowLine

    OledDraftingFrame(
        modifier = modifier
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
            }
            .clickable(
                interactionSource = interactionSource,
                indication = null,
                onClick = {
                    if (!enabled) {
                        view.performNectAdaRejectHaptic()
                    } else {
                        view.performNectAdaTapHaptic()
                        triggerPulse()
                        onClick()
                    }
                }
            ),
        backgroundColor = bgColor,
        borderColor = borderColor,
        overflowColor = overflowColor,
        longOverflow = 5.dp,
        shortOverflow = 2.dp
    ) {
        Box(
            modifier = Modifier
                .fillMaxSize()
                .bayerDither(
                    dotColor = theme.accent,
                    alpha = if (lit) 0.12f else 0.05f,
                    fade = DitherFade.BOTTOM_RIGHT
                )
        )

        Box(
            modifier = Modifier
                .fillMaxSize()
                .padding(
                    horizontal = if (compact) 7.dp else 11.dp,
                    vertical = if (compact) 6.dp else 9.dp
                ),
            contentAlignment = Alignment.Center
        ) {
            if (horizontalCard) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Image(
                        painter = painterResource(id = stratagem.iconRes),
                        contentDescription = stratagem.name,
                        modifier = Modifier.size(if (compact) 46.dp else 60.dp)
                    )
                    Column(
                        modifier = Modifier.weight(1f),
                        verticalArrangement = Arrangement.spacedBy(3.dp)
                    ) {
                        Text(
                            text = stratagem.name.uppercase(),
                            color = Hd2OledPalette.InkStrong,
                            fontFamily = FontFamily.Monospace,
                            fontWeight = FontWeight.Bold,
                            fontSize = 12.sp,
                            letterSpacing = 0.8.sp,
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis
                        )
                        Text(
                            text = if (transmitting) "TRANSMITTING..." else stratagem.arrowsText,
                            color = theme.accent,
                            fontFamily = FontFamily.Monospace,
                            fontWeight = FontWeight.Bold,
                            fontSize = 12.sp,
                            letterSpacing = 0.6.sp,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                        if (!useArrows && !transmitting) {
                            Text(
                                text = stratagem.wasdText,
                                color = Hd2OledPalette.InkMuted,
                                fontFamily = FontFamily.Monospace,
                                fontSize = 8.sp,
                                letterSpacing = 0.5.sp,
                                maxLines = 1
                            )
                        }
                    }
                }
            } else {
                Column(
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(if (compact) 3.dp else 5.dp)
                ) {
                    Image(
                        painter = painterResource(id = stratagem.iconRes),
                        contentDescription = stratagem.name,
                        modifier = Modifier.size(if (compact) 38.dp else 54.dp)
                    )
                    Text(
                        text = stratagem.name.uppercase(),
                        color = Hd2OledPalette.InkStrong,
                        fontFamily = FontFamily.Monospace,
                        fontWeight = FontWeight.Bold,
                        fontSize = if (compact) 9.sp else 11.sp,
                        letterSpacing = 0.5.sp,
                        textAlign = TextAlign.Center,
                        maxLines = if (compact) 1 else 2,
                        overflow = TextOverflow.Ellipsis
                    )
                    Text(
                        text = if (transmitting) "SENDING..." else stratagem.arrowsText,
                        color = theme.accent,
                        fontFamily = FontFamily.Monospace,
                        fontWeight = FontWeight.Bold,
                        fontSize = if (compact) 9.sp else 11.sp,
                        letterSpacing = 0.3.sp,
                        textAlign = TextAlign.Center,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
            }
        }
    }
}

@Composable
private fun Hd2LoadoutEditorScreen(
    isLandscape: Boolean,
    selectedIds: List<String>,
    onSaveIds: (List<String>) -> Unit,
    onDone: () -> Unit
) {
    var draftIds by remember(selectedIds) { mutableStateOf(selectedIds) }
    var selectedCategory by remember { mutableStateOf(Hd2Category.ALL) }
    var searchQuery by remember { mutableStateOf("") }

    val filtered = remember(selectedCategory, searchQuery) {
        val q = searchQuery.trim().lowercase()
        Hd2StratagemCatalog.all.filter { item ->
            val catOk = selectedCategory == Hd2Category.ALL || item.category == selectedCategory
            val qOk = q.isEmpty() ||
                item.name.lowercase().contains(q) ||
                item.subcategory.lowercase().contains(q)
            catOk && qOk
        }
    }

    fun commit(next: List<String>) {
        draftIds = next
        if (next.isNotEmpty()) {
            onSaveIds(next)
        }
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(Hd2OledPalette.Canvas),
        verticalArrangement = Arrangement.spacedBy(7.dp)
    ) {
        // Editor Header Bar
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .height(36.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(
                text = "LOADOUT (${draftIds.size}/${Hd2StratagemCatalog.MAX_DOCK_SLOTS}) · ${Hd2StratagemCatalog.all.size} TOTAL",
                color = Hd2OledPalette.Gold,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.Bold,
                fontSize = 10.sp,
                letterSpacing = 1.0.sp
            )

            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Hd2ChipButton(
                    label = "RESET",
                    accent = Hd2OledPalette.InkPrimary,
                    border = Hd2OledPalette.Border,
                    surface = Hd2OledPalette.CardSurface,
                    onClick = { commit(Hd2StratagemCatalog.defaultLoadoutIds) }
                )
                Hd2ChipButton(
                    label = "CLEAR",
                    accent = Hd2OledPalette.Yellow,
                    border = Hd2OledPalette.YellowBorder,
                    surface = Hd2OledPalette.YellowSurface,
                    onClick = { draftIds = emptyList() }
                )
                Hd2ChipButton(
                    label = "DONE",
                    accent = Hd2OledPalette.Gold,
                    border = Hd2OledPalette.GoldBorder,
                    surface = Hd2OledPalette.GoldSurface,
                    onClick = {
                        if (draftIds.isNotEmpty()) {
                            onSaveIds(draftIds)
                        }
                        onDone()
                    }
                )
            }
        }

        // Equipped Strip (tap any chip to remove it)
        if (draftIds.isNotEmpty()) {
            LazyRow(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                itemsIndexed(draftIds, key = { _, id -> "sel_$id" }) { idx, id ->
                    val def = Hd2StratagemCatalog.byId[id] ?: return@itemsIndexed
                    val theme = categoryTheme(def.category)
                    Row(
                        modifier = Modifier
                            .border(1.dp, theme.border)
                            .background(theme.activeSurface)
                            .clickable {
                                val next = draftIds.filterNot { it == id }
                                draftIds = next
                                if (next.isNotEmpty()) onSaveIds(next)
                            }
                            .padding(horizontal = 7.dp, vertical = 4.dp),
                        horizontalArrangement = Arrangement.spacedBy(5.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Image(
                            painter = painterResource(id = def.iconRes),
                            contentDescription = null,
                            modifier = Modifier.size(16.dp)
                        )
                        Text(
                            text = "${idx + 1}. ${def.name.uppercase()}",
                            color = Hd2OledPalette.InkStrong,
                            fontFamily = FontFamily.Monospace,
                            fontSize = 8.sp,
                            maxLines = 1
                        )
                        Text(
                            text = "×",
                            color = theme.accent,
                            fontFamily = FontFamily.Monospace,
                            fontWeight = FontWeight.Bold,
                            fontSize = 10.sp
                        )
                    }
                }
            }
        }

        // Search input + Category filter pills
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Box(
                modifier = Modifier
                    .weight(if (isLandscape) 0.42f else 1f)
                    .border(1.dp, Hd2OledPalette.Border)
                    .background(Hd2OledPalette.CardSurface)
                    .padding(horizontal = 8.dp, vertical = 6.dp)
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Box(modifier = Modifier.weight(1f)) {
                        if (searchQuery.isEmpty()) {
                            Text(
                                text = "SEARCH STRATAGEM...",
                                color = Hd2OledPalette.InkMuted,
                                fontFamily = FontFamily.Monospace,
                                fontSize = 9.sp,
                                letterSpacing = 0.8.sp
                            )
                        }
                        BasicTextField(
                            value = searchQuery,
                            onValueChange = { searchQuery = it },
                            singleLine = true,
                            cursorBrush = SolidColor(Hd2OledPalette.Gold),
                            textStyle = TextStyle(
                                color = Hd2OledPalette.InkStrong,
                                fontFamily = FontFamily.Monospace,
                                fontSize = 10.sp
                            ),
                            modifier = Modifier.fillMaxWidth()
                        )
                    }
                    if (searchQuery.isNotEmpty()) {
                        Text(
                            text = "×",
                            color = Hd2OledPalette.InkPrimary,
                            fontFamily = FontFamily.Monospace,
                            fontSize = 12.sp,
                            modifier = Modifier
                                .clickable { searchQuery = "" }
                                .padding(start = 6.dp)
                        )
                    }
                }
            }

            if (isLandscape) {
                CategoryFilterRow(
                    selected = selectedCategory,
                    onSelect = { selectedCategory = it },
                    modifier = Modifier.weight(0.58f)
                )
            }
        }

        if (!isLandscape) {
            CategoryFilterRow(
                selected = selectedCategory,
                onSelect = { selectedCategory = it },
                modifier = Modifier.fillMaxWidth()
            )
        }

        // Smooth 60 FPS virtualized catalog grid
        LazyVerticalGrid(
            columns = GridCells.Fixed(if (isLandscape) 3 else 2),
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f),
            contentPadding = PaddingValues(bottom = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            items(filtered, key = { it.id }) { strat ->
                val slotIdx = draftIds.indexOf(strat.id)
                val isSelected = slotIdx >= 0
                val canAdd = draftIds.size < Hd2StratagemCatalog.MAX_DOCK_SLOTS
                val theme = categoryTheme(strat.category)

                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .border(
                            width = if (isSelected) 1.5.dp else 1.dp,
                            color = if (isSelected) theme.accent else Hd2OledPalette.Border
                        )
                        .background(if (isSelected) theme.activeSurface else Hd2OledPalette.CardSurface)
                        .clickable(enabled = isSelected || canAdd) {
                            val next = if (isSelected) {
                                draftIds.filterNot { it == strat.id }
                            } else {
                                draftIds + strat.id
                            }
                            draftIds = next
                            if (next.isNotEmpty()) onSaveIds(next)
                        }
                        .padding(horizontal = 8.dp, vertical = 7.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Image(
                        painter = painterResource(id = strat.iconRes),
                        contentDescription = strat.name,
                        modifier = Modifier.size(34.dp)
                    )
                    Column(
                        modifier = Modifier.weight(1f),
                        verticalArrangement = Arrangement.spacedBy(2.dp)
                    ) {
                        Text(
                            text = strat.name.uppercase(),
                            color = if (isSelected || canAdd) Hd2OledPalette.InkStrong else Hd2OledPalette.InkMuted,
                            fontFamily = FontFamily.Monospace,
                            fontWeight = FontWeight.Bold,
                            fontSize = 9.sp,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                        Text(
                            text = strat.arrowsText,
                            color = if (isSelected || canAdd) theme.accent else Hd2OledPalette.InkMuted,
                            fontFamily = FontFamily.Monospace,
                            fontSize = 9.sp,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                    }
                    if (isSelected) {
                        Box(
                            modifier = Modifier
                                .border(1.dp, theme.accent)
                                .padding(horizontal = 5.dp, vertical = 2.dp)
                        ) {
                            Text(
                                text = "#${slotIdx + 1}",
                                color = theme.accent,
                                fontFamily = FontFamily.Monospace,
                                fontWeight = FontWeight.Bold,
                                fontSize = 8.sp
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun CategoryFilterRow(
    selected: Hd2Category,
    onSelect: (Hd2Category) -> Unit,
    modifier: Modifier = Modifier
) {
    LazyRow(
        modifier = modifier,
        horizontalArrangement = Arrangement.spacedBy(5.dp)
    ) {
        itemsIndexed(Hd2Category.entries) { _, cat ->
            val isSel = cat == selected
            val theme = categoryTheme(cat)
            Hd2ChipButton(
                label = cat.label,
                accent = if (isSel) theme.accent else Hd2OledPalette.InkMuted,
                border = if (isSel) theme.border else Hd2OledPalette.Border,
                surface = if (isSel) theme.activeSurface else Hd2OledPalette.CardSurface,
                onClick = { onSelect(cat) }
            )
        }
    }
}

@Composable
private fun Hd2ChipButton(
    label: String,
    accent: Color,
    border: Color,
    surface: Color,
    onClick: () -> Unit
) {
    val view = LocalView.current
    val interactionSource = remember { MutableInteractionSource() }
    val pressed by interactionSource.collectIsPressedAsState()
    val (pulsing, triggerPulse) = rememberTapPulse(durationMs = 150L)
    val scale by animateFloatAsState(
        targetValue = if (pressed) 0.93f else 1f,
        animationSpec = tween(durationMillis = 55),
        label = "hd2ChipScale"
    )
    val lit = pressed || pulsing
    Box(
        modifier = Modifier
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
            }
            .border(if (lit) 1.5.dp else 1.dp, if (lit) accent else border)
            .background(if (lit) Hd2OledPalette.SurfacePressed else surface)
            .clickable(
                interactionSource = interactionSource,
                indication = null,
                onClick = {
                    view.performNectAdaTapHaptic()
                    triggerPulse()
                    onClick()
                }
            )
            .padding(horizontal = 8.dp, vertical = 5.dp),
        contentAlignment = Alignment.Center
    ) {
        Text(
            text = label,
            color = accent,
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.Bold,
            fontSize = 9.sp,
            letterSpacing = 0.8.sp,
            maxLines = 1
        )
    }
}
