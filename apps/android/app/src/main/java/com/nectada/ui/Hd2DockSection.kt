package com.nectada.ui

import android.content.Context
import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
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
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.nectada.service.LinkUiState

private object Hd2OledPalette {
    val Canvas = Color(0xFF000000)
    val Border = Color(0xFF222228)
    val InkStrong = Color(0xFFD4D4D8)
    val InkPrimary = Color(0xFFA1A1AA)
    val InkMuted = Color(0xFF52525B)

    // Authentic Helldivers 2 category tints, tuned for OLED burn-in safety
    val Gold = Color(0xFFC9B269)
    val GoldBorder = Color(0xFF5A4E27)
    val GoldSurface = Color(0xFF141106)

    val Red = Color(0xFFDC6455)
    val RedBorder = Color(0xFF5B2B25)
    val RedSurface = Color(0xFF160908)

    val Cyan = Color(0xFF49ADC9)
    val CyanBorder = Color(0xFF1F4B58)
    val CyanSurface = Color(0xFF061317)

    val Green = Color(0xFF679552)
    val GreenBorder = Color(0xFF2C4622)
    val GreenSurface = Color(0xFF0A1407)
}

private data class CategoryTheme(
    val accent: Color,
    val border: Color,
    val activeSurface: Color
)

private fun categoryTheme(category: Hd2Category): CategoryTheme = when (category) {
    Hd2Category.MISSION -> CategoryTheme(Hd2OledPalette.Gold, Hd2OledPalette.GoldBorder, Hd2OledPalette.GoldSurface)
    Hd2Category.ORBITAL, Hd2Category.EAGLE, Hd2Category.BUZZARD ->
        CategoryTheme(Hd2OledPalette.Red, Hd2OledPalette.RedBorder, Hd2OledPalette.RedSurface)
    Hd2Category.SUPPORT -> CategoryTheme(Hd2OledPalette.Cyan, Hd2OledPalette.CyanBorder, Hd2OledPalette.CyanSurface)
    Hd2Category.DEFENSIVE -> CategoryTheme(Hd2OledPalette.Green, Hd2OledPalette.GreenBorder, Hd2OledPalette.GreenSurface)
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
    activeStratagemId: String?,
    editing: Boolean,
    onToggleInputMode: () -> Unit,
    onOpenEditor: () -> Unit,
    onCloseEditor: () -> Unit,
    onSaveLoadoutIds: (List<String>) -> Unit,
    onFireStratagem: (Hd2StratagemDef) -> Unit
) {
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
        verticalArrangement = Arrangement.spacedBy(8.dp)
    ) {
        topBar()

        // Sub-header: Keybind switch (WASD / ARROWS) + Customize Loadout button
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .border(1.dp, Hd2OledPalette.Border)
                .background(Hd2OledPalette.Canvas)
                .padding(horizontal = 10.dp, vertical = 6.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(1.dp)
            ) {
                Text(
                    text = "// HD2_STRATAGEM_PAD (${loadout.size}/${Hd2StratagemCatalog.MAX_DOCK_SLOTS})",
                    color = Hd2OledPalette.Gold,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.Bold,
                    fontSize = 10.sp,
                    letterSpacing = 1.1.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
                Text(
                    text = "HOLD LCTRL ON PC · VARIABLE SCANCODE",
                    color = Hd2OledPalette.InkMuted,
                    fontFamily = FontFamily.Monospace,
                    fontSize = 8.sp,
                    letterSpacing = 0.7.sp,
                    maxLines = 1
                )
            }

            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Hd2ChipButton(
                    label = if (useArrows) "ARROWS" else "WASD",
                    accent = Hd2OledPalette.Gold,
                    border = Hd2OledPalette.GoldBorder,
                    surface = Hd2OledPalette.GoldSurface,
                    onClick = onToggleInputMode
                )
                Hd2ChipButton(
                    label = "EDIT",
                    accent = Hd2OledPalette.InkStrong,
                    border = Hd2OledPalette.Border,
                    surface = Hd2OledPalette.Canvas,
                    onClick = onOpenEditor
                )
            }
        }

        // Flexible 1..8 slot responsive grid
        Hd2FlexibleStratagemGrid(
            loadout = loadout,
            isLandscape = isLandscape,
            useArrows = useArrows,
            enabled = state.isLinked && !busy,
            activeStratagemId = activeStratagemId,
            onFireStratagem = onFireStratagem,
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f)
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
                text = "TAP EDIT TO ADD STRATAGEMS (UP TO 8)",
                color = Hd2OledPalette.InkMuted,
                fontFamily = FontFamily.Monospace,
                fontSize = 11.sp,
                letterSpacing = 1.0.sp
            )
        }
        return
    }

    // Single stratagem: centered showcase card
    if (count == 1) {
        val strat = loadout[0]
        Box(modifier = modifier, contentAlignment = Alignment.Center) {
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
        modifier = modifier,
        verticalArrangement = Arrangement.spacedBy(7.dp)
    ) {
        for (rowItems in rows) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f),
                horizontalArrangement = Arrangement.spacedBy(7.dp)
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
    val interactionSource = remember { MutableInteractionSource() }
    val pressed by interactionSource.collectIsPressedAsState()
    val (pulsing, triggerPulse) = rememberTapPulse()
    val scale by animateFloatAsState(
        targetValue = if (pressed) 0.94f else 1f,
        animationSpec = tween(durationMillis = 60),
        label = "hd2TileScale"
    )
    val lit = transmitting || pressed || pulsing

    val theme = categoryTheme(stratagem.category)
    val borderColor = if (lit) theme.accent else theme.border
    val bgColor = if (lit) theme.activeSurface else Hd2OledPalette.Canvas

    Box(
        modifier = modifier
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
            }
            .border(if (lit) 1.5.dp else 1.dp, borderColor)
            .background(bgColor)
            .clickable(
                interactionSource = interactionSource,
                indication = null,
                onClick = {
                    triggerPulse()
                    onClick()
                }
            )
            .padding(
                horizontal = if (compact) 6.dp else 10.dp,
                vertical = if (compact) 6.dp else 8.dp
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
        modifier = Modifier.fillMaxSize(),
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
                    surface = Hd2OledPalette.Canvas,
                    onClick = { commit(Hd2StratagemCatalog.defaultLoadoutIds) }
                )
                Hd2ChipButton(
                    label = "CLEAR",
                    accent = Hd2OledPalette.Red,
                    border = Hd2OledPalette.RedBorder,
                    surface = Hd2OledPalette.Canvas,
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
                    .background(Hd2OledPalette.Canvas)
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
                        .background(if (isSelected) theme.activeSurface else Hd2OledPalette.Canvas)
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
                surface = if (isSel) theme.activeSurface else Hd2OledPalette.Canvas,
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
            .background(if (lit) Color(0xFF1D1D24) else surface)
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
